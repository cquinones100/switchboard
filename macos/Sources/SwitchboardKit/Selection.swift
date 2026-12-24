import Foundation

/// What is selected in a pane, by its rows from the oldest, so it stays on
/// its text as more scrolls by.
public struct Selection: Equatable {
    public struct Place: Comparable {
        public var row: Int
        public var col: Int

        public init(row: Int, col: Int) { (self.row, self.col) = (row, col) }

        public static func < (one: Place, other: Place) -> Bool {
            (one.row, one.col) < (other.row, other.col)
        }
    }

    /// What a drag takes at a time, by how many clicks began it, or copy
    /// mode's rectangle.
    public enum Unit { case character, word, line, block }

    /// Its first cell and its last.
    public private(set) var start: Place
    public private(set) var end: Place
    private let unit: Unit
    public var isBlock: Bool { unit == .block }
    /// What was taken first, which it always holds.
    private let anchor: (start: Place, end: Place)

    public init(at place: Place, by unit: Unit, in text: PaneText) {
        self.unit = unit
        anchor = Self.taken(at: place, unit, text)
        (start, end) = anchor
    }

    public mutating func extend(to place: Place, in text: PaneText) {
        if unit == .block {
            let (one, other) = (anchor.start, place)
            start = Place(row: min(one.row, other.row), col: min(one.col, other.col))
            end = Place(row: max(one.row, other.row), col: max(one.col, other.col))
            return
        }
        let now = Self.taken(at: place, unit, text)
        (start, end) = (min(anchor.start, now.start), max(anchor.end, now.end))
    }

    public static func == (one: Selection, other: Selection) -> Bool {
        (one.start, one.end, one.isBlock) == (other.start, other.end, other.isBlock)
    }

    private static func taken(at place: Place, _ unit: Unit, _ text: PaneText) -> (start: Place, end: Place) {
        let cells = text.line(place.row)?.cells ?? []
        guard unit == .word || unit == .line, cells.indices.contains(place.col) else { return (place, place) }
        var (first, last) = (place.col, place.col)
        if unit == .line {
            (first, last) = (0, cells.count - 1)
        } else {
            let kind = Kind(cells[place.col])
            while first > 0, Kind(cells[first - 1]) == kind { first -= 1 }
            while last + 1 < cells.count, Kind(cells[last + 1]) == kind { last += 1 }
        }
        return (Place(row: place.row, col: first), Place(row: place.row, col: last))
    }

    private enum Kind {
        case blank, word, mark

        /// A word holds what a path or an address does.
        init(_ cell: Cell) {
            guard let scalar = cell.text.unicodeScalars.first else {
                self = .word
                return
            }
            let isWord = scalar.properties.isAlphabetic || scalar.properties.numericType != nil
            self = scalar == " " ? .blank : isWord || "_-./~:@%+=?&#".unicodeScalars.contains(scalar) ? .word : .mark
        }
    }

    /// The columns of a row it holds.
    public func cols(in row: Int, of count: Int) -> Range<Int>? {
        guard (start.row...end.row).contains(row), count > 0 else { return nil }
        if isBlock { return min(start.col, count)..<min(end.col + 1, count) }
        let first = row == start.row ? min(start.col, count) : 0
        let last = row == end.row ? min(end.col + 1, count) : count
        return first..<max(first, last)
    }
}
