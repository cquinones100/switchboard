import SwiftUI
import SwitchboardKit

/// The colors of the boxes and of mission control's window, the design's
/// boards 232 to 239, beside the ones the workspace's cells have.
struct Look: Equatable {
    let theme: Theme
    /// How the keys its words name are pressed (`withMacKeys`), so a change
    /// of them draws the words again.
    private let keys = KeyTable.current

    init(theme: Theme) { self.theme = theme }

    var text: Color { Color(theme.text) }
    var dim: Color { named(8) }
    var accent: Color { named(6) }
    var yellow: Color { named(3) }
    var red: Color { named(1) }
    var green: Color { named(2) }
    var purple: Color { named(5) }
    /// Text on the accent.
    var onAccent: Color { theme.isLight ? .white : Color(theme.background) }
    var window: Color { Color(theme.background) }
    var list: Color { shade(0x11121A, 0xF1F2F5) }
    var card: Color { shade(0x1B1E29, 0xF7F7F9) }
    var box: Color { shade(0x20243A, 0xFFFFFF) }
    var field: Color { shade(0x15161E, 0xF1F2F5) }
    var chosen: Color { shade(0x262B40, 0xE3E8F2) }
    var line: Color { shade(0x2A2E3D, 0xDCDEE4) }

    private func named(_ index: UInt8) -> Color {
        Color(theme.rgb(.index(index), standard: theme.text))
    }

    func shade(_ dark: Int, _ light: Int) -> Color {
        let hex = theme.isLight ? light : dark
        let part = { (shift: Int) in Double(hex >> shift & 0xFF) / 255 }
        return Color(.sRGB, red: part(16), green: part(8), blue: part(0))
    }

    func color(_ cell: CellColor) -> Color { Color(theme.rgb(cell, standard: theme.text)) }
}

/// The sizes every view takes its own from, in points, the ones boards 273 to
/// 275 state for their look in between.
enum Scale {
    // Text.
    static let text = 12.5
    static let title = 13.0
    /// What stands beside the text: a button's words, a fact.
    static let plain = 12.0
    /// The smallest words there are.
    static let small = 11.0
    /// A chevron or a mark beside words.
    static let glyph = 9.0
    /// How tall a line of the text is.
    static let textLine = 16.0

    // Heights.
    /// The top of a window: its buttons, its title and what is typed in one.
    static let top = 36.0
    static let header = 58.0
    static let caption = 24.0
    static let foot = 24.0
    /// A heading over rows.
    static let head = 22.0
    static let row = 22.0
    /// A row of two lines.
    static let tab = 38.0
    /// A tab's card.
    static let card = 72.0
    static let field = 24.0
    /// The smallest thing pressed.
    static let button = 20.0
    /// What is only read: a chip, a tab's number, a key.
    static let pill = 16.0
    static let pillWidth = 28.0
    /// The picture of a person or a source, over two lines.
    static let face = 28.0
    static let dot = 8.0
    static let meter = 4.0
    static let band = 3.0

    // Paddings and gaps.
    /// Between two lines of one row.
    static let lead = 3.0
    /// Within a row.
    static let space = 6.0
    static let pad = 8.0
    /// Between parts, and a page's own margin.
    static let wide = 10.0
    /// Between cards, columns and panes.
    static let gap = Arrangement.gap
    static let cardPad = 6.0
    static let headGap = 2.0
    static let fieldGap = 4.0
    /// Around buttons that stand in one track, and between them.
    static let track = 2.0
    /// What shows between two views side by side.
    static let hairline = 1.0
    /// Between two lines of words read at length.
    static let leading = 3.0
    /// Around a pane's screen.
    static let inset = CGSize(width: 10, height: 8)

    // Corners.
    static let round = 5.0
    static let corner = 8.0
}

/// The colors of the workspace's window (boards 242 and 243), the system's
/// rather than the terminal's.
extension Look {
    var ring: Color { shade(0x0A84FF, 0x007AFF) }
    var side: Color { shade(0x2A2A2C, 0xECECEE) }
    var desk: Color { shade(0x1E1E20, 0xF6F6F7) }
    /// The row in front.
    var lit: Color { (theme.isLight ? Color.black : .white).opacity(theme.isLight ? 0.09 : 0.13) }
    var edge: Color { (theme.isLight ? Color.black : .white).opacity(0.12) }
    var quiet: Color { (theme.isLight ? Color.black : .white).opacity(0.55) }
    /// The button in front among a tab's views, over its color.
    var segment: Color { shade(0x5B5B61, 0xFFFFFF) }

    /// The header of a tab of that color, under its band.
    func tint(_ color: Core.TabColor) -> Color {
        Color(color.rgb).opacity(theme.isLight && !color.isVivid ? 0.4 : 0.2)
    }
}

extension Color {
    init(_ rgb: RGB) { self.init(cgColor: rgb.cgColor) }
}

extension RGB {
    var nsColor: NSColor { NSColor(cgColor: cgColor) ?? .textColor }
}

private struct LookKey: EnvironmentKey {
    static let defaultValue = Look(theme: .dark)
}

extension EnvironmentValues {
    var look: Look {
        get { self[LookKey.self] }
        set { self[LookKey.self] = newValue }
    }
}

/// Where the cursor of the text typed into was last drawn, in its window.
final class Caret {
    var rect = CGRect.zero
}

private struct NamesKeysKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    /// Whether the words are Switchboard's own, whose keys are shown as they
    /// are pressed on a Mac.
    var namesKeys: Bool {
        get { self[NamesKeysKey.self] }
        set { self[NamesKeysKey.self] = newValue }
    }
}

private struct SoughtKey: EnvironmentKey { static let defaultValue = "" }

extension EnvironmentValues {
    /// The words a search is looking for.
    var sought: String {
        get { self[SoughtKey.self] }
        set { self[SoughtKey.self] = newValue }
    }
}

extension AttributedString {
    /// With each place it says `words` marked, whatever their case.
    func marking(_ words: String, in look: Look) -> AttributedString {
        if words.isEmpty { return self }
        var marked = self
        var from = marked.startIndex
        while let at = marked[from...].range(of: words, options: [.caseInsensitive, .diacriticInsensitive]) {
            marked[at].backgroundColor = look.yellow.opacity(0.4)
            from = at.upperBound
        }
        return marked
    }
}

private struct ComposedKey: EnvironmentKey { static let defaultValue = "" }
private struct CaretKey: EnvironmentKey { static let defaultValue = Caret() }

extension EnvironmentValues {
    /// What the text input is composing (TextInput.swift).
    var composed: String {
        get { self[ComposedKey.self] }
        set { self[ComposedKey.self] = newValue }
    }
    var caret: Caret {
        get { self[CaretKey.self] }
        set { self[CaretKey.self] = newValue }
    }
}

/// Text being typed, its cursor drawn: the server has the keys, so no field
/// of the system's holds it.
struct TypedText: View {
    @Environment(\.look) private var look
    @Environment(\.composed) private var composed
    @Environment(\.caret) private var caret
    /// None where nothing is being typed.
    let typed: Typed?
    let placeholder: String
    var hasKeys = true

    var body: some View {
        let parts = typed?.parts ?? (before: "", after: "")
        HStack(spacing: 0) {
            Text(parts.before).foregroundStyle(look.text)
            if typed != nil, hasKeys {
                Text(composed).underline().foregroundStyle(look.text)
                Rectangle().fill(look.accent).frame(width: 1.5, height: Scale.textLine)
                    .background(
                        GeometryReader { place in
                            let at = place.frame(in: .global)
                            Color.clear.onChange(of: at, initial: true) { caret.rect = at }
                        })
            }
            if (typed?.text ?? "").isEmpty, composed.isEmpty {
                Text(placeholder).foregroundStyle(look.dim)
            } else {
                Text(parts.after).foregroundStyle(look.text)
            }
            Spacer(minLength: 0)
        }
        .lineLimit(1)
        .accessibilityElement(children: .combine)
    }
}

extension String {
    /// Its keys as they are pressed on a Mac, in its marks.
    var withMacKeys: String { KeyTable.marking(KeyTable.current, in: self) }
}

/// A button drawn as its label alone, the keys staying the server's.
struct Bare: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.7 : 1).contentShape(Rectangle()).pointed()
    }
}

extension View {
    /// Lit while the mouse is over it.
    func lit() -> some View { modifier(Lit()) }

    func onRightClick(_ act: @escaping () -> Void) -> some View {
        overlay(RightClick(act: act))
    }
}

private struct Lit: ViewModifier {
    @State private var isUnderMouse = false

    func body(content: Content) -> some View {
        content.brightness(isUnderMouse ? 0.06 : 0).onHover { isUnderMouse = $0 }
    }
}

/// Takes the right button's presses alone, which SwiftUI gives no gesture: a
/// `ClickedWindow` finds the one under the mouse.
struct RightClick: View {
    let act: () -> Void

    var body: some View { MouseMark(says: .rightClick(act)) }

    /// Answers a right click, or a click with control held, by the one under it.
    fileprivate static func takes(_ event: NSEvent, in window: NSWindow) -> Bool {
        // As any click, one with control held only brings a window behind forward.
        let isRight =
            event.type == .rightMouseDown
            || event.type == .leftMouseDown && event.modifierFlags.contains(.control) && window.isKeyWindow
        guard isRight, window.attachedSheet == nil, let content = window.contentView,
            case .rightClick(let act) = MouseMark.at(event.locationInWindow, in: content, .rightClick).says
        else { return false }
        act()
        return true
    }
}

/// A window whose views take right clicks by `onRightClick` and `RightClick`.
/// It has them here, after every monitor of the app's events, which run in no
/// order of their own.
class ClickedWindow: NSWindow {
    override func sendEvent(_ event: NSEvent) {
        if !RightClick.takes(event, in: self) { super.sendEvent(event) }
    }
}
