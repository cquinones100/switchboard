import Foundation

/// A line typed in a view that keeps the keys for itself, edited as the
/// workspace's own fields are (crates/ui/src/field.rs).
public struct TypedLine: Equatable {
    private var scalars: [Unicode.Scalar] = []
    private var cursor = 0

    public init(_ text: String = "") {
        scalars = Array(text.unicodeScalars)
        cursor = scalars.count
    }

    public var text: String { String(String.UnicodeScalarView(scalars)) }
    /// As a field draws it.
    public var typed: Typed { Typed(text: text, cursor: cursor) }

    /// Types or edits with a key; whether it did something with it.
    mutating func take(_ key: Key) -> Bool {
        switch (key.code, key.mods) {
        case (.char(let typed), Mods()), (.char(let typed), Mods(shift: true)):
            scalars.insert(typed, at: cursor)
            cursor += 1
        case (.named("Backspace"), Mods()): delete(from: cursor - 1)
        case (.named("Backspace"), Mods(alt: true)), (.char("w"), Mods(ctrl: true)): delete(from: wordBefore)
        case (.char("u"), Mods(ctrl: true)): delete(from: 0)
        case (.named("Delete"), Mods()): if cursor < scalars.count { scalars.remove(at: cursor) }
        case (.named("Left"), Mods()): cursor = max(0, cursor - 1)
        case (.named("Right"), Mods()): cursor = min(scalars.count, cursor + 1)
        case (.named("Left"), Mods(alt: true)), (.char("b"), Mods(alt: true)): cursor = wordBefore
        case (.named("Right"), Mods(alt: true)), (.char("f"), Mods(alt: true)): cursor = wordAfter
        case (.named("Home"), Mods()): cursor = 0
        case (.named("End"), Mods()): cursor = scalars.count
        default: return false
        }
        return true
    }

    private mutating func delete(from start: Int) {
        let start = max(0, start)
        scalars.removeSubrange(start..<cursor)
        cursor = start
    }

    private var wordBefore: Int {
        var at = cursor
        while at > 0, scalars[at - 1] == " " { at -= 1 }
        while at > 0, scalars[at - 1] != " " { at -= 1 }
        return at
    }

    private var wordAfter: Int {
        var at = cursor
        while at < scalars.count, scalars[at] == " " { at += 1 }
        while at < scalars.count, scalars[at] != " " { at += 1 }
        return at
    }
}
