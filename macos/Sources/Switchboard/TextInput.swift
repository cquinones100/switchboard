import AppKit
import SwitchboardKit

/// The system's text input over the panes: Option's dead keys, an input
/// method and dictation compose here (`composed`, drawn at the cursor), and
/// what they commit goes to the server as typed.
extension WorkspaceView: NSTextInputClient {
    /// Gives a key to the text input; one it makes no text of is sent as the
    /// key it is.
    func compose(_ event: NSEvent) {
        composing = event
        isTaken = false
        let isHandled = inputContext?.handleEvent(event) == true
        composing = nil
        if !isHandled, !isTaken { type(event.characters ?? "") }
    }

    /// Commits what is being composed as it stands, before anything else is
    /// done.
    func commitComposed() {
        if composed.isEmpty { return }
        unmarkText()
        inputContext?.discardMarkedText()
    }

    private func type(_ text: String) {
        if text.isEmpty { return }
        settleFocused()
        for key in KeyMap.keys(typing: text) { send(.key(key)) }
    }

    private func setComposed(_ text: String) {
        if !composed.isEmpty { setNeedsDisplay(composedRect) }
        composed = text
        if !composed.isEmpty { setNeedsDisplay(composedRect) }
        inputContext?.invalidateCharacterCoordinates()
    }

    private func plain(_ string: Any) -> String {
        (string as? NSAttributedString)?.string ?? string as? String ?? ""
    }

    // MARK: Where it is drawn

    private var composedText: NSAttributedString {
        NSAttributedString(
            string: composed,
            attributes: [
                .font: painter.font, .underlineStyle: NSUnderlineStyle.single.rawValue,
                .foregroundColor: painter.theme.text.nsColor,
                .backgroundColor: painter.theme.background.nsColor,
            ])
    }

    /// At the cursor, or where it last was while the program hides it,
    /// moved left to fit the window.
    private var composedRect: NSRect {
        let at = rect(lastCursor.x, lastCursor.y, 1, 1)
        let width = composedText.size().width.rounded(.up)
        let x = max(0, min(at.minX, bounds.width - width))
        return NSRect(x: x, y: at.minY, width: max(width, at.width), height: at.height)
    }

    func drawComposed() {
        if composed.isEmpty { return }
        let rect = composedRect
        painter.theme.background.nsColor.setFill()
        rect.fill()
        composedText.draw(in: rect)
    }

    // MARK: NSTextInputClient

    func insertText(_ string: Any, replacementRange: NSRange) {
        isTaken = true
        setComposed("")
        type(plain(string))
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        isTaken = true
        setComposed(plain(string))
    }

    /// What is composed stands as typed, as when the input source changes.
    func unmarkText() {
        let text = composed
        setComposed("")
        type(text)
    }

    func hasMarkedText() -> Bool { !composed.isEmpty }

    func markedRange() -> NSRange {
        composed.isEmpty
            ? NSRange(location: NSNotFound, length: 0)
            : NSRange(location: 0, length: composed.utf16.count)
    }

    func selectedRange() -> NSRange { NSRange(location: composed.utf16.count, length: 0) }

    /// A key it has no use for.
    override func doCommand(by selector: Selector) {
        isTaken = true
        if let composing { sendKey(KeyMap.press(for: composing, keys: nil, isEasy: false)) }
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    func attributedSubstring(
        forProposedRange range: NSRange, actualRange: NSRangePointer?
    ) -> NSAttributedString? { nil }

    func characterIndex(for point: NSPoint) -> Int { NSNotFound }

    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        window?.convertToScreen(convert(composedRect, to: nil)) ?? .zero
    }
}

private extension RGB {
    var nsColor: NSColor { NSColor(cgColor: cgColor) ?? .textColor }
}
