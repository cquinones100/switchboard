import Foundation

/// The keys the browser view has for itself, as a terminal's has them
/// (src/browser/view.rs): the view's own whatever the page is doing, and
/// Vimium's while no field of the page is being typed in, which only the page
/// can say. Every other key is the page's.
public struct PageKeys: Equatable {
    public enum Act: Equatable {
        case back, forward, close, reload, menu, editAddress, buttons
        case zoom(SiteZooms.Step)
        /// Labels what can be clicked.
        case hints
        case copy
        case find
        /// The next match of what was last found, or the one before.
        case findAgain(isBack: Bool)
        /// By a short way, or half the view.
        case scroll(isDown: Bool)
        case scrollHalf(isDown: Bool)
        case scrollToEnd(isBottom: Bool)
        /// The first `g` of `gg`, which waits for the second.
        case wait
    }

    public enum Does: Equatable {
        case act(Act)
        /// The page's while a field of it is being typed in.
        case unlessTyping(Act)
        /// Copies what is chosen on the page, which has the key when nothing
        /// is.
        case copyOrPages
        case pages

        /// What is done once the page has said whether a field of it is
        /// being typed in and whether text is chosen on it; the key is the
        /// page's with none.
        public func act(isTyping: Bool, hasChosen: Bool) -> Act? {
            switch self {
            case .act(let act): act
            case .unlessTyping(.copy): isTyping || !hasChosen ? nil : .copy
            case .unlessTyping(let act): isTyping ? nil : act
            case .copyOrPages: hasChosen ? .copy : nil
            case .pages: nil
            }
        }
    }

    /// Whether something was found, for `n` and `N`.
    public var hasFound = false
    private var isAfterG = false

    public init() {}

    public mutating func press(_ key: Key) -> Does {
        let wasAfterG = isAfterG
        isAfterG = false
        let key = key.normalized
        if let step = SiteZooms.Step(key) { return .act(.zoom(step)) }
        switch (key.code, key.mods) {
        case (.char("["), Mods(alt: true)): return .act(.back)
        case (.char("]"), Mods(alt: true)): return .act(.forward)
        case (.named("Esc"), Mods(alt: true)): return .act(.close)
        case (.char(";"), Mods(alt: true)): return .act(.hints)
        case (.char("l"), Mods(ctrl: true)): return .act(.editAddress)
        case (.char("f"), Mods(ctrl: true)): return .act(.find)
        case (.char("r"), Mods(ctrl: true)): return .act(.reload)
        case (.char("o"), Mods(ctrl: true)): return .act(.menu)
        case (.function(6), Mods()): return .act(.buttons)
        case (.char("c"), Mods(ctrl: true)): return .copyOrPages
        case (.char("d"), Mods(ctrl: true)): return .unlessTyping(.scrollHalf(isDown: true))
        case (.char("u"), Mods(ctrl: true)): return .unlessTyping(.scrollHalf(isDown: false))
        case (.char("j"), Mods()): return .unlessTyping(.scroll(isDown: true))
        case (.char("k"), Mods()): return .unlessTyping(.scroll(isDown: false))
        case (.char("g"), Mods()) where wasAfterG: return .unlessTyping(.scrollToEnd(isBottom: false))
        case (.char("g"), Mods()):
            isAfterG = true
            return .unlessTyping(.wait)
        case (.char("G"), Mods()): return .unlessTyping(.scrollToEnd(isBottom: true))
        case (.char("H"), Mods()): return .unlessTyping(.back)
        case (.char("L"), Mods()): return .unlessTyping(.forward)
        case (.char("r"), Mods()): return .unlessTyping(.reload)
        case (.char("/"), Mods()): return .unlessTyping(.find)
        case (.char("n"), Mods()) where hasFound: return .unlessTyping(.findAgain(isBack: false))
        case (.char("N"), Mods()) where hasFound: return .unlessTyping(.findAgain(isBack: true))
        case (.char("f"), Mods()): return .unlessTyping(.hints)
        case (.char("y"), Mods()): return .unlessTyping(.copy)
        default: return .pages
        }
    }
}

/// The labels over what can be clicked on a page, as the terminal's are
/// (src/browser/hints.rs): all of one length, so none starts another.
public struct PageHints: Equatable {
    /// Something that can be clicked: where it takes a click, and the corner
    /// its label goes at, on the page as it is drawn.
    public struct Target: Equatable {
        public let label: String
        public let click: CGPoint
        public let corner: CGPoint
    }

    public enum Does: Equatable {
        /// The labels left changed.
        case narrowed
        /// The labels go, with nothing clicked.
        case gone
        case click(CGPoint)
        case nothing
    }

    /// The easiest to reach first.
    private static let letters = Array("sadfjklewcmpgh")

    private let targets: [Target]
    public private(set) var typed = ""

    /// None when there is nothing to click.
    public init?(_ places: [(click: CGPoint, corner: CGPoint)]) {
        if places.isEmpty { return nil }
        targets = zip(Self.labels(places.count), places).map { Target(label: $0, click: $1.click, corner: $1.corner) }
    }

    static func labels(_ count: Int) -> [String] {
        var (length, most) = (1, letters.count)
        while most < count { (length, most) = (length + 1, most * letters.count) }
        return (0..<count).map { number in
            var rest = number
            var label = ""
            for _ in 0..<length {
                label.append(letters[rest % letters.count])
                rest /= letters.count
            }
            return label
        }
    }

    /// The ones what is typed starts.
    public var left: [Target] { targets.filter { $0.label.hasPrefix(typed) } }

    public mutating func press(_ key: Key) -> Does {
        switch (key.code, key.mods) {
        case (.named("Esc"), _): return .gone
        case (.named("Backspace"), _): return typed.popLast() == nil ? .nothing : .narrowed
        case (.char(let scalar), Mods()), (.char(let scalar), Mods(shift: true)):
            typed += String(Character(scalar)).lowercased()
            let left = left
            if left.isEmpty { return .gone }
            return left.count == 1 && left[0].label == typed ? .click(left[0].click) : .narrowed
        default: return .nothing
        }
    }
}
