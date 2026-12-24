import Foundation

/// Copy mode: a cursor moved over a pane's rows by the keyboard with the keys
/// a terminal's has (src/mux/server.rs's `copy_key`), which selects from where
/// `v` was pressed, copies with `y` or Enter and searches the history.
public struct CopyMode {
    public enum Does: Equatable {
        case nothing, moved, copy, leave
        /// Moves the view alone, by rows back.
        case scroll(Double)
        /// Looks for this from the cursor on, or back.
        case search(String, isDown: Bool)
    }

    public private(set) var cursor: Selection.Place
    private var from: (place: Selection.Place, unit: Selection.Unit)?
    /// What is being typed to look for.
    private var asking: (typed: String, isDown: Bool)?
    /// What was last looked for.
    private var sought: (pattern: String, isDown: Bool)?
    private var isLost = false

    /// Starts at the pane's cursor, or its last row.
    public init(in text: PaneText) {
        let at = text.grid.cursor
        cursor = Selection.Place(
            row: text.isLive ? text.grid.history + (at?.row ?? text.grid.rows - 1) : Int(text.position.rounded(.up)),
            col: text.isLive ? at?.col ?? 0 : 0)
    }

    /// Starts on a match, which it selects, from the last rows up.
    public init?(on words: String, in text: PaneText) {
        cursor = Selection.Place(row: text.total - 1, col: text.grid.cols)
        guard let found = text.find(NSRegularExpression.escapedPattern(for: words), from: cursor, isDown: false)
        else { return nil }
        cursor = found.end
        from = (found.start, .character)
        sought = (NSRegularExpression.escapedPattern(for: words), false)
    }

    /// The line under the pane's rows, while it has something to say.
    public var line: String? {
        if let asking { return (asking.isDown ? "/" : "?") + asking.typed + "▏" }
        return isLost ? sought.map { "Pattern not found: \($0.pattern)" } : nil
    }

    public func selection(in text: PaneText) -> Selection? {
        guard let from else { return nil }
        var selection = Selection(at: from.place, by: from.unit, in: text)
        selection.extend(to: cursor, in: text)
        return selection
    }

    /// Lets go of what is selected.
    public mutating func deselect() { from = nil }

    /// Goes to the next match, round the ends when there is none that way,
    /// or says there is none.
    public mutating func search(_ pattern: String, isDown: Bool, in text: PaneText) {
        let ends = (Selection.Place(row: 0, col: -1), Selection.Place(row: text.total - 1, col: text.grid.cols))
        let found =
            text.find(pattern, from: cursor, isDown: isDown)
            ?? text.find(pattern, from: isDown ? ends.0 : ends.1, isDown: isDown)
        isLost = found == nil
        if let found { cursor = found.start }
    }

    /// Keeps the cursor among the rows in view.
    public mutating func hold(in text: PaneText) {
        let first = Int(text.position.rounded(.up))
        cursor.row = min(max(cursor.row, first), first + text.grid.rows - 1)
    }

    public mutating func press(_ key: Key, in text: PaneText) -> Does {
        if asking != nil { return ask(key) }
        isLost = false
        let (page, half) = (text.grid.rows, max(1, text.grid.rows / 2))
        let first = Int(text.position.rounded(.up))
        switch (key.code, key.mods) {
        case (.char("h"), Mods()), (.named("Left"), Mods()): cursor.col -= 1
        case (.char("l"), Mods()), (.named("Right"), Mods()): cursor.col += 1
        case (.char("j"), Mods()), (.named("Down"), Mods()): cursor.row += 1
        case (.char("k"), Mods()), (.named("Up"), Mods()): cursor.row -= 1
        case (.char("w"), Mods()): next(in: text, isBig: false)
        case (.char("W"), _): next(in: text, isBig: true)
        case (.char("e"), Mods()): end(in: text, isBig: false)
        case (.char("E"), _): end(in: text, isBig: true)
        case (.char("b"), Mods()): back(in: text, isBig: false)
        case (.char("B"), _): back(in: text, isBig: true)
        case (.char("d"), Mods(ctrl: true)): cursor.row += half
        case (.char("u"), Mods(ctrl: true)): cursor.row -= half
        case (.char("f"), Mods(ctrl: true)), (.named("PageDown"), Mods()): cursor.row += page
        case (.char("b"), Mods(ctrl: true)), (.named("PageUp"), Mods()): cursor.row -= page
        case (.char("e"), Mods(ctrl: true)): return .scroll(-1)
        case (.char("y"), Mods(ctrl: true)): return .scroll(1)
        case (.char("g"), Mods()): cursor.row = 0
        case (.char("G"), _): cursor.row = text.total - 1
        case (.char("H"), _): cursor.row = first
        case (.char("M"), _): cursor.row = first + (text.grid.rows - 1) / 2
        case (.char("L"), _): cursor.row = first + text.grid.rows - 1
        case (.char("0"), Mods()), (.named("Home"), Mods()): cursor.col = 0
        case (.char("$"), _), (.named("End"), Mods()): cursor.col = text.grid.cols - 1
        case (.char("^"), _): cursor.col = text.line(cursor.row)?.cells.firstIndex { $0.text != " " } ?? 0
        case (.char("v"), Mods()), (.char(" "), Mods()): start(.character)
        case (.char("V"), _): start(.line)
        case (.char("v"), Mods(ctrl: true)): start(.block)
        case (.char("/"), _): asking = ("", true)
        case (.char("?"), _): asking = ("", false)
        case (.char("n"), Mods()): return again(isSameWay: true)
        case (.char("N"), _): return again(isSameWay: false)
        case (.char("y"), Mods()), (.named("Enter"), Mods()): return from == nil ? .nothing : .copy
        case (.named("Esc"), Mods()) where from != nil: from = nil
        case (.char("q"), Mods()), (.named("Esc"), Mods()), (.char("c"), Mods(ctrl: true)): return .leave
        default: return .nothing
        }
        cursor.row = min(max(cursor.row, 0), text.total - 1)
        cursor.col = min(max(cursor.col, 0), text.grid.cols - 1)
        return .moved
    }

    /// Takes what is pasted as what to look for: whether it asked for that.
    public mutating func paste(_ text: String) -> Bool {
        asking?.typed += text
        return asking != nil
    }

    private mutating func ask(_ key: Key) -> Does {
        switch (key.code, key.mods.ctrl) {
        case (.named("Esc"), _), (.char("c"), true): asking = nil
        case (.named("Backspace"), _): _ = asking?.typed.popLast()
        case (.char("u"), true): asking?.typed = ""
        case (.named("Enter"), _):
            (sought, asking) = (asking.map { ($0.typed, $0.isDown) }, nil)
            if sought?.pattern.isEmpty == true { sought = nil }
            return again(isSameWay: true)
        case (.char(let scalar), false): asking?.typed.unicodeScalars.append(scalar)
        default: return .nothing
        }
        return .moved
    }

    private func again(isSameWay: Bool) -> Does {
        sought.map { .search($0.pattern, isDown: $0.isDown == isSameWay) } ?? .moved
    }

    /// Pressed again, it selects nothing.
    private mutating func start(_ unit: Selection.Unit) {
        from = from?.unit == unit ? nil : (cursor, unit)
    }

    // MARK: By words

    private enum Kind { case blank, word, mark }

    private func kind(_ at: Selection.Place, _ text: PaneText, _ isBig: Bool) -> Kind {
        guard let cells = text.line(at.row)?.cells, cells.indices.contains(at.col) else { return .blank }
        // The rest of a wide character has no text.
        guard let scalar = cells[at.col].text.unicodeScalars.first else { return .word }
        if scalar == " " { return .blank }
        let isWord = scalar == "_" || scalar.properties.isAlphabetic || scalar.properties.numericType != nil
        return isBig || isWord ? .word : .mark
    }

    /// The cell after or before one; `nil` past the rows there are to read.
    private func cell(_ step: Int, from at: Selection.Place, _ text: PaneText) -> Selection.Place? {
        var to = Selection.Place(row: at.row, col: at.col + step)
        if !(0..<text.grid.cols).contains(to.col) {
            to = Selection.Place(row: at.row + step, col: step > 0 ? 0 : text.grid.cols - 1)
        }
        return text.line(to.row) == nil ? nil : to
    }

    /// Whether two cells beside each other are of one word.
    private func isOne(_ one: Selection.Place, _ other: Selection.Place, _ text: PaneText, _ isBig: Bool) -> Bool {
        let isCut = one.row != other.row && text.line(min(one.row, other.row))?.wraps != true
        return !isCut && kind(one, text, isBig) == kind(other, text, isBig)
    }

    private mutating func next(in text: PaneText, isBig: Bool) {
        var at = cursor
        if kind(at, text, isBig) != .blank {
            while let to = cell(1, from: at, text), isOne(at, to, text, isBig) { at = to }
            guard let to = cell(1, from: at, text) else { return }
            at = to
        }
        while kind(at, text, isBig) == .blank {
            guard let to = cell(1, from: at, text) else { return }
            at = to
        }
        cursor = at
    }

    private mutating func end(in text: PaneText, isBig: Bool) { edge(1, in: text, isBig) }
    private mutating func back(in text: PaneText, isBig: Bool) { edge(-1, in: text, isBig) }

    /// To the far edge of the word that way.
    private mutating func edge(_ step: Int, in text: PaneText, _ isBig: Bool) {
        guard var at = cell(step, from: cursor, text) else { return }
        while kind(at, text, isBig) == .blank {
            guard let to = cell(step, from: at, text) else { return }
            at = to
        }
        while let to = cell(step, from: at, text), isOne(at, to, text, isBig) { at = to }
        cursor = at
    }
}
