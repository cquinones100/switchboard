import Foundation

/// A pane's rows from its oldest: its history's, read from the server as they
/// are scrolled to, then its screen's. Where it is scrolled to is the app's
/// own, a part of a row too, so a terminal showing the pane stays where it is.
public struct PaneText {
    public struct Line: Equatable {
        public let cells: [Cell]
        /// Whether it goes on in the next.
        public let wraps: Bool
    }

    public private(set) var grid: PaneGrid
    /// The row at the view's top while it is scrolled back.
    private var top: Double?
    private var read: [Int: Line] = [:]
    /// Whether what was read may have changed since.
    private var isStale = false
    /// How often the history's rows may have been numbered again.
    public private(set) var renumberings = 0

    /// The most rows the server gives at once (src/mux/frontends/grid.rs).
    static let mostRows = 1000

    public init(_ grid: PaneGrid) { self.grid = grid }

    public var isLive: Bool { top == nil }
    /// The row at the view's top.
    public var position: Double { top ?? Double(grid.history) }
    public var total: Int { grid.history + grid.rows }

    /// The pane's screen as it is now.
    public mutating func take(_ now: PaneGrid) {
        let isAnotherShape = now.cols != grid.cols || now.history < grid.history
        if isAnotherShape {
            read = [:]
            renumberings += 1
        } else if now.history == grid.history, hasScrolled(to: now) {
            // Full, a history loses a row for each it gains.
            isStale = true
            renumberings += 1
        }
        grid = now
        if let top { go(to: top) }
    }

    /// Whether another screen may be this one scrolled: its first row with
    /// words is another, where one drawn again in place mostly has it still.
    private func hasScrolled(to now: PaneGrid) -> Bool {
        let first = grid.cells.rows.firstIndex { row in row.contains { $0.text != " " } }
        guard let first, now.cells.rows.indices.contains(first) else { return false }
        return now.cells.rows[first].map(\.text) != grid.cells.rows[first].map(\.text)
    }

    public mutating func move(back rows: Double) { go(to: position - rows) }

    /// To a place between the oldest rows (0) and the live ones (1).
    public mutating func move(to share: Double) {
        go(to: min(max(share, 0), 1) * Double(grid.history))
    }

    public mutating func goLive() { top = nil }

    private mutating func go(to row: Double) {
        top = row >= Double(grid.history) ? nil : max(0, row)
    }

    /// Scrolls no more than it takes for a row to be in view.
    public mutating func reveal(_ row: Int) {
        let first = Int(position.rounded(.up))
        if row < first { go(to: Double(row)) }
        if row >= first + grid.rows { go(to: Double(row - grid.rows + 1)) }
    }

    /// A row; `nil` for one of the history's not read yet.
    public func line(_ row: Int) -> Line? {
        let onScreen = row - grid.history
        guard onScreen >= 0 else { return read[row] }
        guard onScreen < grid.rows else { return nil }
        return Line(cells: grid.cells.rows[onScreen], wraps: grid.wraps[onScreen])
    }

    /// The rows of the history to read for what is in view, with a few
    /// screens around it; `nil` with all of them there.
    public var wanted: Range<Int>? {
        guard top != nil else { return nil }
        let first = Int(position)
        let shown = first..<min(first + grid.rows + 1, grid.history)
        if !isStale, shown.allSatisfy({ read[$0] != nil }) { return nil }
        let around = 2 * grid.rows
        return max(0, first - around)..<min(shown.upperBound + around, grid.history)
    }

    /// Takes rows of the history, read when it had `total`.
    mutating func take(_ rows: Range<Int>, _ lines: [Core.Row], total: Int) {
        // More that came since leaves them numbered as they are; one that
        // shrank doesn't, and its screen is on its way.
        if total < grid.history { return }
        if isStale { read = [:] }
        isStale = false
        for row in rows { read[row] = Line(cells: Self.blank(grid.cols), wraps: false) }
        for line in lines {
            read[line.row] = Line(cells: Cells.row(line, cols: grid.cols), wraps: line.wraps)
        }
    }

    private static func blank(_ cols: Int) -> [Cell] { Array(repeating: .blank, count: cols) }

    /// The rows of a selection that are the history's and not read.
    public func missing(for selection: Selection) -> [Range<Int>] {
        let first = selection.start.row
        let rows = first..<max(first, min(selection.end.row + 1, grid.history))
        // One read already is what its highlight is drawn over.
        guard !rows.isEmpty, isStale || rows.contains(where: { read[$0] == nil }) else { return [] }
        return stride(from: rows.lowerBound, to: rows.upperBound, by: Self.mostRows).map {
            $0..<min($0 + Self.mostRows, rows.upperBound)
        }
    }

    /// Whether a selection is over other text than it was, by the rows both
    /// have: one that went into the history isn't read yet, nor changed.
    public func differs(from before: PaneText, in selection: Selection) -> Bool {
        if selection.end.row >= total { return true }
        if renumberings != before.renumberings, selection.start.row < grid.history { return true }
        return (selection.start.row...selection.end.row).contains { row in
            guard let now = line(row), let was = before.line(row) else { return false }
            let cells = { (line: Line) in
                selection.cols(in: row, of: line.cells.count).map { line.cells[$0].map(\.text) }
            }
            return cells(now) != cells(was)
        }
    }

    /// What is selected as text: a line the width cut in rows whole again,
    /// and none with the blanks it ends in.
    public func text(of selection: Selection) -> String {
        var text = ""
        for row in selection.start.row...selection.end.row {
            guard let line = line(row), let cols = selection.cols(in: row, of: line.cells.count) else {
                continue
            }
            var part = line.cells[cols].map(\.text).joined()
            let goesOn = !selection.isBlock && line.wraps && cols.upperBound == line.cells.count
            if !goesOn { part = String(part.reversed().drop { $0 == " " }.reversed()) }
            text += part
            if !goesOn, row < selection.end.row { text += "\n" }
        }
        return text
    }

    /// The match of a regular expression after a place, or before it: smart
    /// case, a pattern with no capital matching either, and one that is no
    /// expression looked for as it is written.
    public func find(
        _ pattern: String, from place: Selection.Place, isDown: Bool
    ) -> (start: Selection.Place, end: Selection.Place)? {
        let options: NSRegularExpression.Options = pattern.contains(where: \.isUppercase) ? [] : .caseInsensitive
        let written = NSRegularExpression.escapedPattern(for: pattern)
        guard !pattern.isEmpty,
            let sought = (try? NSRegularExpression(pattern: pattern, options: options))
                ?? (try? NSRegularExpression(pattern: written, options: options))
        else { return nil }
        // The rows as the lines the width cut them from.
        var lines: [Range<Int>] = []
        var first = 0
        for row in 0..<total where line(row)?.wraps != true || row == total - 1 {
            lines.append(first..<row + 1)
            first = row + 1
        }
        for rows in isDown ? lines : lines.reversed() {
            if isDown ? rows.upperBound <= place.row : rows.lowerBound > place.row { continue }
            var (text, places) = ("", [Selection.Place]())
            for row in rows {
                for (col, cell) in (line(row)?.cells ?? []).enumerated() {
                    text += cell.text
                    places += Array(repeating: Selection.Place(row: row, col: col), count: cell.text.utf16.count)
                }
            }
            while text.last == " " { text.removeLast() }
            let matches = sought.matches(in: text, range: NSRange(location: 0, length: text.utf16.count))
                .filter { $0.range.length > 0 }
                .map { (start: places[$0.range.location], end: places[$0.range.upperBound - 1]) }
            let found = isDown ? matches.first { $0.start > place } : matches.last { $0.start < place }
            if let found { return found }
        }
        return nil
    }

    /// The link at a place: the one its cell was given, else a web address
    /// written there, followed over the rows it wraps onto.
    public func link(at place: Selection.Place) -> String? {
        guard let line = line(place.row), line.cells.indices.contains(place.col) else { return nil }
        if let link = line.cells[place.col].link { return link }
        // A program that wraps its own lines fills both ends of the rows.
        let wraps = { (row: Int) in
            guard let line = self.line(row), let next = self.line(row + 1) else { return false }
            return line.wraps || (line.cells.last?.text != " " && next.cells.first?.text != " ")
        }
        var first = place.row, last = place.row
        while first > 0, wraps(first - 1) { first -= 1 }
        while wraps(last) { last += 1 }
        var text = "", at = 0
        for row in first...last {
            for (col, cell) in (self.line(row)?.cells ?? []).enumerated() {
                if (row, col) == (place.row, place.col) { at = text.utf16.count }
                text += cell.text
            }
        }
        let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
        let all = NSRange(location: 0, length: text.utf16.count)
        let found = detector?.matches(in: text, range: all).first { $0.range.contains(at) }
        guard let found, let range = Range(found.range, in: text) else { return nil }
        let address = text[range]
        // Not a file's name that reads as a site's, such as main.rs.
        return address.contains("://") ? String(address) : nil
    }
}
