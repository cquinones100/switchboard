import AppKit
import SwitchboardKit

/// A box drawn over a view that keeps the keys, where what is composed in
/// that view is to show, at the box's own cursor.
protocol ComposingBox: NSView {
    var lent: String { get set }
    var lentRect: NSRect { get }
}

extension CellPainter {
    func composed(_ text: String) -> NSAttributedString {
        NSAttributedString(
            string: text,
            attributes: [
                .font: font, .underlineStyle: NSUnderlineStyle.single.rawValue,
                .foregroundColor: theme.text.nsColor, .backgroundColor: theme.background.nsColor,
            ])
    }
}

/// The mouse pointer, hidden while you type until the mouse moves. Hiding it
/// waits on the window server, for up to 12 ms, so it is done once a move and
/// after the key is sent.
enum TypedPointer {
    private static var hiddenAt: NSPoint?
    /// Another app in front shows it again.
    private static let leaving = NotificationCenter.default.addObserver(
        forName: NSApplication.didResignActiveNotification, object: nil, queue: nil
    ) { _ in hiddenAt = nil }

    static func hide(
        at place: NSPoint = NSEvent.mouseLocation, by hide: () -> Void = { NSCursor.setHiddenUntilMouseMoves(true) }
    ) {
        _ = leaving
        if place == hiddenAt { return }
        hiddenAt = place
        hide()
    }
}

/// A view whose keys are the server's: the workspace, a box or mission
/// control. What types goes through the system's text input: dead
/// keys, an input method and dictation compose here (`composed`, drawn where
/// it will be typed), and what they commit goes to the server as typed.
class TypingView: NSView, NSTextInputClient {
    var typing = Typing()
    /// What the text input is composing, the key it was given, and whether
    /// it made anything of it.
    private(set) var composed = ""
    private var composing: NSEvent?
    private var isTaken = false

    /// Something is about to be sent: a key, or text with none.
    func willType(_ key: Key?) {}
    /// Whether it has a use of its own for a key.
    func takes(_ key: Key) -> Bool { false }
    func takes(pasted text: String) -> Bool { false }
    /// Where what is composed is drawn, and that it is to be drawn again.
    var composedRect: NSRect { .zero }
    func redrawComposed() {}
    /// Whether it has the keys macOS would take for a control or a menu.
    var takesEquivalents: Bool { window?.firstResponder === self }

    override func keyDown(with event: NSEvent) {
        let press = typing.press(of: event)
        if press == .mac { return super.keyDown(with: event) }
        defer { TypedPointer.hide() }
        if press.isMeta {
            commitComposed()
            return sendKey(press)
        }
        // What is being composed has every key until it is done.
        if press == .text || hasMarkedText() { return compose(event) }
        sendKey(press)
    }

    func sendKey(_ press: KeyMap.Press) {
        switch press {
        case .key(let key): willType(key)
        case .program: willType(nil)
        case .text, .mac: break
        }
        switch press {
        case .key(let key): if !takes(key) { typing.send(.key(key, on: typing.on())) }
        case .program(let key): typing.send(.program(key, on: typing.on()))
        case .text, .mac: break
        }
    }

    /// The keys macOS would take for a control or a menu: any with Ctrl, a
    /// function key, the `M-` keys, and Cmd's but for those left to it.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let press = typing.press(of: event)
        let isCommand = event.modifierFlags.contains(.command)
        var isOurs = event.modifierFlags.contains(.control) || press.isMeta
        if case .key(let key) = press, case .function = key.code { isOurs = true }
        guard isCommand ? press != .mac : isOurs, takesEquivalents else {
            return super.performKeyEquivalent(with: event)
        }
        if isCommand {
            commitComposed()
            sendKey(press)
        } else {
            keyDown(with: event)
        }
        return true
    }

    @objc func paste(_ sender: Any?) {
        guard let text = NSPasteboard.general.string(forType: .string) else { return }
        commitComposed()
        willType(nil)
        if !takes(pasted: text) { typing.send(.paste(text, on: typing.on())) }
    }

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

    /// Drops what is being composed, its server gone.
    func forgetComposed() {
        setComposed("")
        inputContext?.discardMarkedText()
    }

    private func type(_ text: String) {
        if text.isEmpty { return }
        for key in KeyMap.keys(typing: text) {
            willType(key)
            if !takes(key) { typing.send(.key(key, on: typing.on())) }
        }
    }

    private func setComposed(_ text: String) {
        if text == composed { return }
        redrawComposed()
        composed = text
        redrawComposed()
        inputContext?.invalidateCharacterCoordinates()
    }

    private func plain(_ string: Any) -> String {
        (string as? NSAttributedString)?.string ?? string as? String ?? ""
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

    /// A key it has no use for. One from a page in it goes on up, as WebKit
    /// takes a key a view stops for one done, and then never gives ⌘V back
    /// to the menus.
    override func doCommand(by selector: Selector) {
        guard window?.firstResponder === self else { return super.doCommand(by: selector) }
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
