import Foundation

public struct Cell: Equatable {
    /// Empty where the wide character before it covers the cell.
    public var text = " "
    public var fg = CellColor.standard
    public var bg = CellColor.standard
    public var attributes: Attributes = []
    public var link: String?

    public static let blank = Cell()
}

/// Rows of cells, as the server's messages fill them.
public struct Cells: Equatable {
    public private(set) var cols = 0
    public private(set) var rows: [[Cell]] = []

    public init() {}

    /// Takes a screen's changes; gives the rows they redraw.
    public mutating func take(_ screen: Screen) -> IndexSet {
        if screen.whole || screen.cols != cols || screen.rows != rows.count {
            self = Cells(cols: screen.cols, rows: screen.rows, first: 0, changed: screen.changed)
            return IndexSet(integersIn: 0..<screen.rows)
        }
        put(screen.changed, first: 0)
        return IndexSet(screen.changed.map(\.y).filter { rows.indices.contains($0) })
    }

    /// The rows a pane's history gives, the first of them `history.first`.
    public init(_ history: History, cols: Int) {
        self.init(cols: cols, rows: history.given, first: history.first, changed: history.rows)
    }

    /// The cursor a box's own field draws at the end of what is typed
    /// (crates/ui/src/field.rs), or over the character it is on.
    public var fieldCursor: (x: Int, y: Int)? {
        for (y, row) in rows.enumerated() {
            if let x = row.firstIndex(where: { $0.text == "▏" }) { return (x, y) }
        }
        for (y, row) in rows.enumerated() {
            let reversed = row.indices.filter { row[$0].attributes.contains(.reversed) }
            if reversed.count == 1 { return (reversed[0], y) }
        }
        return nil
    }

    /// A box shown as cells.
    public init(_ box: CellsBox) {
        self.init(cols: box.cols, rows: box.rows, first: 0, changed: box.lines)
    }

    private init(cols: Int, rows: Int, first: Int, changed: [Row]) {
        self.cols = cols
        self.rows = Array(repeating: Array(repeating: .blank, count: cols), count: rows)
        put(changed, first: first)
    }

    private mutating func put(_ changed: [Row], first: Int) {
        for row in changed where rows.indices.contains(row.y - first) {
            for run in row.runs {
                for (offset, text) in run.cells.enumerated() where run.x + offset < cols {
                    rows[row.y - first][run.x + offset] = Cell(
                        text: text, fg: run.fg, bg: run.bg, attributes: run.attributes,
                        link: run.link)
                }
            }
        }
    }

    public subscript(col: Int, row: Int) -> Cell? {
        guard rows.indices.contains(row), rows[row].indices.contains(col) else { return nil }
        return rows[row][col]
    }

    /// The link at a place: the one the cell was given, else a web address
    /// written there in a pane, followed over the rows it wraps onto.
    public func link(atCol col: Int, row: Int, in area: PaneArea?) -> String? {
        if let link = self[col, row]?.link { return link }
        guard let area else { return nil }
        let left = area.x, right = area.x + area.cols - 1
        let isWritten = { (col: Int, row: Int) in (self[col, row] ?? .blank).text != " " }
        let wraps = { (row: Int) in isWritten(right, row) && isWritten(left, row + 1) }
        var top = row, bottom = row
        while top > area.y, wraps(top - 1) { top -= 1 }
        while bottom < area.y + area.rows - 1, wraps(bottom) { bottom += 1 }
        var text = "", place = 0
        for y in top...bottom {
            for x in left...right {
                if (x, y) == (col, row) { place = text.utf16.count }
                text += self[x, y]?.text ?? " "
            }
        }
        let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
        let all = NSRange(location: 0, length: text.utf16.count)
        let found = detector?.matches(in: text, range: all).first { $0.range.contains(place) }
        guard let found, let range = Range(found.range, in: text) else { return nil }
        let address = text[range]
        // Not a file's name that reads as a site's, such as main.rs.
        return address.contains("://") ? String(address) : nil
    }

    /// The background the server gives a pane without the keys where its
    /// program set none; `nil` for the pane with them, which keeps the app's
    /// own. A pane's history comes without it.
    public func tint(of area: PaneArea) -> CellColor? {
        var counts: [CellColor: Int] = [:]
        for row in area.y..<area.y + area.rows {
            for col in area.x..<area.x + area.cols {
                guard let cell = self[col, row] else { continue }
                if cell.bg == .standard { return nil }
                counts[cell.bg, default: 0] += 1
            }
        }
        return counts.max { $0.value < $1.value }?.key
    }
}
