import Foundation

/// The address bar's text as Vim's keys edit it, one line, as the terminal's
/// is (src/browser/typing.rs, whose editor is crates/vim). In Insert mode the
/// Mac's own text field types, with its input methods and shortcuts, so this
/// has the keys of the other modes alone: it is given the text as they begin
/// (`leaveInsert`) and says where to type as they end.
public struct VimLine {
    public enum Mode: Equatable {
        case insert, normal, visual
    }

    public enum Does: Equatable {
        case nothing, moved
        /// Esc in Normal mode: done editing.
        case leave
    }

    private struct State {
        let text: [Character]
        let at: Int
    }

    public private(set) var mode = Mode.insert
    private var text: [Character]
    private var at: Int
    /// Where Visual mode began, and whether it has the whole line.
    private var anchor = 0
    private var isWhole = false
    /// What was last cut or copied, which the clipboard is.
    public var register = ""

    private var undos: [State] = []
    private var redos: [State] = []
    /// As it was before what is being typed.
    private var before: State

    /// What is typed of a command: its operator, the counts before and after
    /// it, and the key that waits for another.
    private var asked: Character?
    private var (times, count) = ("", "")
    private var waiting: Character?
    private var lastFind: (how: Character, what: Character)?

    /// Typing after `text`.
    public init(_ text: String) {
        self.text = Array(text)
        at = self.text.count
        before = State(text: self.text, at: at)
    }

    public var string: String { String(text) }

    /// What is drawn chosen, in UTF-16 as AppKit counts: the character the
    /// cursor is on, what Visual mode chose, or where Insert mode types.
    public var selection: NSRange {
        let its = mode == .insert ? at..<at : chosen
        return NSRange(
            location: String(text[..<its.lowerBound]).utf16.count, length: String(text[its]).utf16.count)
    }

    private var chosen: Range<Int> {
        if mode == .visual, isWhole { return 0..<text.count }
        let from = mode == .visual ? anchor : at
        let end = min(max(from, at) + 1, text.count)
        return min(from, at, end)..<end
    }

    // MARK: What the text field did

    /// Esc in Insert mode, what was typed being one change.
    public mutating func leaveInsert(_ now: String, cursor: Int) {
        text = Array(now)
        (mode, at) = (.normal, max(0, index(of: cursor) - 1))
        remember(before)
    }

    /// Goes where a click in the text put the cursor.
    public mutating func go(to cursor: Int) {
        (mode, at) = (.normal, index(of: cursor))
        forget()
        clamp()
    }

    /// Takes what the text field changed by itself, a paste or a drop: one
    /// put over the cursor goes before the character it is on.
    public mutating func took(_ now: String) {
        let was = State(text: text, at: at)
        let new = Array(now)
        let rest = text.dropFirst(at + 1)
        let isOverCursor =
            mode == .normal && at < text.count && new.count >= at + rest.count
            && new.starts(with: text[..<at]) && new.suffix(rest.count).elementsEqual(rest)
        if isOverCursor {
            let pasted = new[at..<(new.count - rest.count)]
            text.insert(contentsOf: pasted, at: at)
            at += max(0, pasted.count - 1)
        } else {
            text = new
        }
        mode = .normal
        forget()
        clamp()
        remember(was)
    }

    private func index(of utf16: Int) -> Int {
        var left = utf16
        return text.firstIndex {
            left -= $0.utf16.count
            return left < 0
        } ?? text.count
    }

    // MARK: The keys

    public mutating func press(_ key: Key) -> Does {
        if mode == .insert { return .nothing }
        let key = key.normalized
        switch (key.code, key.mods) {
        case (.named("Esc"), _), (.char("["), Mods(ctrl: true)): return escape()
        case (.char("r"), Mods(ctrl: true)):
            forget()
            step(from: \.redos, to: \.undos)
            return .moved
        case (.char(let scalar), Mods()): return take(Character(scalar))
        case _ where waiting != nil:
            // It takes a letter, which none of these types.
            forget()
            return .moved
        case (.named("Left"), _), (.named("Backspace"), _): return take("h")
        case (.named("Right"), _): return take("l")
        case (.named("Home"), _): return take("^")
        case (.named("End"), _): return take("$")
        case (.named("Delete"), _): return take("x")
        default: return .nothing
        }
    }

    private mutating func escape() -> Does {
        let isIdle = mode == .normal && asked == nil && waiting == nil && count.isEmpty
        forget()
        if isIdle { return .leave }
        mode = .normal
        return .moved
    }

    private mutating func forget() { (asked, times, count, waiting) = (nil, "", "", nil) }

    private mutating func take(_ key: Character) -> Does {
        defer { clamp() }
        if let waiting {
            self.waiting = nil
            return finish(waiting, with: key)
        }
        if ("1"..."9").contains(key) || key == "0" && !count.isEmpty {
            count.append(key)
            return .moved
        }
        let takesObject = asked != nil || mode == .visual
        if "fFtTr".contains(key) || takesObject && "ia".contains(key) {
            waiting = key
            return .moved
        }
        if let to = motion(key) { return go(to) }
        if let asked {
            if asked == key { return onWhole(key) }
            forget()
            return .nothing
        }
        return mode == .visual ? inVisual(key) : command(key)
    }

    /// More than any line's length.
    private static let most = 9999

    private var number: Int {
        let typed = { (count: String) in count.isEmpty ? 1 : min(Int(count) ?? Self.most, Self.most) }
        return min(typed(times) * typed(count), Self.most)
    }

    private mutating func finish(_ waiting: Character, with key: Character) -> Does {
        switch waiting {
        case "r":
            let its = mode == .visual ? chosen : at..<(at + number)
            let isOperatorsKey = asked != nil
            forget()
            guard !isOperatorsKey, !its.isEmpty, its.upperBound <= text.count else { return .nothing }
            let end = mode == .visual ? its.lowerBound : its.upperBound - 1
            change { $0.replaceSubrange(its, with: its.map { _ in key }) }
            (mode, at) = (.normal, end)
            return .moved
        case "i", "a":
            guard key == "w" || key == "W", let its = word(isBig: key == "W", isAround: waiting == "a") else {
                forget()
                return .nothing
            }
            if let asked { return operate(asked, on: its) }
            (anchor, at, isWhole) = (its.lowerBound, its.upperBound - 1, false)
            forget()
            return .moved
        default:
            lastFind = (waiting, key)
            guard let to = find(waiting, key, isAgain: false) else {
                forget()
                return .nothing
            }
            return go(to)
        }
    }

    // MARK: Motions

    /// Where a motion goes, and whether an operator has the character there.
    private typealias Motion = (to: Int, isInclusive: Bool)

    private func motion(_ key: Character) -> Motion? {
        let isBig = key.isUppercase
        switch key {
        case "h": return (max(0, at - number), false)
        case "l", " ": return (min(text.count, at + number), false)
        case "0": return (0, false)
        case "^", "_": return (firstLetter, false)
        case "$": return (max(0, text.count - 1), true)
        case "w", "W":
            // `cw` stops at the word's end.
            if asked == "c", at < text.count, !text[at].isWhitespace {
                var to = end(from: at, isBig: isBig)
                for _ in 1..<max(number, 1) { to = end(from: to + 1, isBig: isBig) }
                return (to, true)
            }
            return (repeated { next(from: $0, isBig: isBig) }, false)
        case "e", "E": return (repeated { end(from: $0 + 1, isBig: isBig) }, true)
        case "b", "B": return (repeated { back(from: $0, isBig: isBig) }, false)
        case ";", ",":
            guard let lastFind else { return (at, false) }
            let turned: [Character: Character] = ["f": "F", "F": "f", "t": "T", "T": "t"]
            let how = key == ";" ? lastFind.how : turned[lastFind.how] ?? lastFind.how
            return find(how, lastFind.what, isAgain: true) ?? (at, false)
        default: return nil
        }
    }

    private var firstLetter: Int { text.firstIndex { !$0.isWhitespace } ?? 0 }

    private func repeated(_ step: (Int) -> Int) -> Int { (0..<number).reduce(at) { at, _ in step(at) } }

    private func find(_ how: Character, _ what: Character, isAgain: Bool) -> Motion? {
        let isAhead = how == "f" || how == "t"
        let isShort = how == "t" || how == "T"
        var from = at
        // Again, one that stops short is beside the one it found.
        if isAgain, isShort, number == 1 { from += isAhead ? 1 : -1 }
        for _ in 0..<number {
            let found =
                isAhead
                ? text.indices.first { $0 > from && text[$0] == what }
                : text.indices.last { $0 < from && text[$0] == what }
            guard let found else { return nil }
            from = found
        }
        return (isShort ? from + (isAhead ? -1 : 1) : from, isAhead)
    }

    /// What kind of character is at a place: a blank, a word's or another.
    private func kind(_ at: Int, isBig: Bool) -> Int {
        let its = text[at]
        if its.isWhitespace { return 0 }
        return isBig || its.isLetter || its.isNumber || its == "_" ? 1 : 2
    }

    private func next(from start: Int, isBig: Bool) -> Int {
        var at = start
        guard at < text.count else { return at }
        let its = kind(at, isBig: isBig)
        while at < text.count, its != 0, kind(at, isBig: isBig) == its { at += 1 }
        while at < text.count, kind(at, isBig: isBig) == 0 { at += 1 }
        return at
    }

    /// The end of the word at a place, or of the next one.
    private func end(from start: Int, isBig: Bool) -> Int {
        var at = start
        while at < text.count, kind(at, isBig: isBig) == 0 { at += 1 }
        guard at < text.count else { return max(0, text.count - 1) }
        while at + 1 < text.count, kind(at + 1, isBig: isBig) == kind(at, isBig: isBig) { at += 1 }
        return at
    }

    private func back(from start: Int, isBig: Bool) -> Int {
        var at = min(start, text.count) - 1
        while at > 0, kind(at, isBig: isBig) == 0 { at -= 1 }
        while at > 0, kind(at - 1, isBig: isBig) == kind(at, isBig: isBig) { at -= 1 }
        return max(0, at)
    }

    /// The word the cursor is in, with the blanks by it for `aw`.
    private func word(isBig: Bool, isAround: Bool) -> Range<Int>? {
        guard at < text.count else { return nil }
        let its = kind(at, isBig: isBig)
        var (start, end) = (at, at + 1)
        while start > 0, kind(start - 1, isBig: isBig) == its { start -= 1 }
        while end < text.count, kind(end, isBig: isBig) == its { end += 1 }
        if isAround, its != 0 {
            let wordsEnd = end
            while end < text.count, kind(end, isBig: isBig) == 0 { end += 1 }
            while end == wordsEnd, start > 0, kind(start - 1, isBig: isBig) == 0 { start -= 1 }
        }
        return start..<end
    }

    private mutating func go(_ motion: Motion) -> Does {
        if let asked {
            let (from, to) = (min(at, motion.to), max(at, motion.to))
            return operate(asked, on: from..<max(from, min(text.count, to + (motion.isInclusive ? 1 : 0))))
        }
        forget()
        at = motion.to
        return .moved
    }

    // MARK: Changes

    private mutating func command(_ key: Character) -> Does {
        let number = number
        let ahead = at..<max(at, min(text.count, at + number))
        switch key {
        case "d", "c", "y":
            (asked, times, count) = (key, count, "")
            return .moved
        case "x": return operate("d", on: ahead)
        case "X": return operate("d", on: max(0, at - number)..<at)
        case "s": return operate("c", on: ahead)
        case "D": return operate("d", on: at..<text.count)
        case "C": return operate("c", on: at..<text.count)
        case "S": return onWhole("c")
        case "Y": return onWhole("y")
        case "i": type(at: at)
        case "a": type(at: min(text.count, at + 1))
        // A line of its own, before this one or after it, would break it.
        case "A", "o": type(at: text.count)
        case "I", "O": type(at: firstLetter)
        case "v", "V": (mode, anchor, isWhole) = (.visual, at, key == "V")
        case "~":
            turn(ahead)
            at = ahead.upperBound
        case "p", "P":
            let put = Array(String(repeating: Self.oneLine(register), count: number))
            if put.isEmpty { break }
            let place = key == "p" ? min(text.count, at + 1) : at
            change { $0.insert(contentsOf: put, at: place) }
            at = place + put.count - 1
        case "u": for _ in 0..<number { step(from: \.undos, to: \.redos) }
        default:
            forget()
            return .nothing
        }
        forget()
        return .moved
    }

    private mutating func inVisual(_ key: Character) -> Does {
        let its = chosen
        switch key {
        case "d", "x", "X", "D": return operate("d", on: its)
        case "c", "s", "S", "C", "R": return operate("c", on: its)
        case "y", "Y": return operate("y", on: its)
        case "p", "P":
            // What it replaces isn't cut, so the same can be put again.
            let put = Array(Self.oneLine(register))
            change { $0.replaceSubrange(its, with: put) }
            (mode, at) = (.normal, its.lowerBound + max(0, put.count - 1))
        case "~":
            turn(its)
            (mode, at) = (.normal, its.lowerBound)
        case "o": (anchor, at) = (at, anchor)
        case "v", "V":
            let isLeaving = isWhole == (key == "V")
            if isLeaving { mode = .normal } else { isWhole = key == "V" }
        default:
            forget()
            return .nothing
        }
        forget()
        return .moved
    }

    private mutating func turn(_ its: Range<Int>) {
        change { text in
            let turned = text[its].flatMap { $0.isUppercase ? $0.lowercased() : $0.uppercased() }
            text.replaceSubrange(its, with: turned)
        }
    }

    private mutating func onWhole(_ asked: Character) -> Does {
        let was = at
        let does = operate(asked, on: 0..<text.count)
        if asked == "y" { at = was }
        return does
    }

    private mutating func operate(_ asked: Character, on its: Range<Int>) -> Does {
        forget()
        mode = .normal
        if its.isEmpty, asked != "c" { return .nothing }
        let was = State(text: text, at: at)
        if !its.isEmpty { register = String(text[its]) }
        at = its.lowerBound
        if asked == "y" { return .moved }
        text.removeSubrange(its)
        if asked == "c" { type(at: at, since: was) } else { remember(was) }
        return .moved
    }

    private mutating func type(at place: Int, since was: State? = nil) {
        before = was ?? State(text: text, at: at)
        (mode, at) = (.insert, place)
    }

    private mutating func change(_ change: (inout [Character]) -> Void) {
        let was = State(text: text, at: at)
        change(&text)
        remember(was)
    }

    /// Keeps how it was before a change, when it was one.
    private mutating func remember(_ was: State) {
        if was.text == text { return }
        undos.append(was)
        redos = []
    }

    private mutating func step(from: WritableKeyPath<VimLine, [State]>, to: WritableKeyPath<VimLine, [State]>) {
        guard let state = self[keyPath: from].popLast() else { return }
        self[keyPath: to].append(State(text: text, at: state.at))
        (text, at) = (state.text, state.at)
        clamp()
    }

    /// Outside Insert mode the cursor is on a character.
    private mutating func clamp() {
        at = min(max(0, at), mode == .insert ? text.count : max(0, text.count - 1))
    }

    /// What is put, on the one line an address is.
    private static func oneLine(_ text: String) -> String { text.filter { !$0.isNewline && $0 != "\t" } }
}
