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

    /// A box shown as cells.
    public init(_ box: CellsBox) {
        (cols, rows) = (box.cols, Self.blank(box.cols, box.rows))
        for row in box.lines where rows.indices.contains(row.y) {
            for run in row.runs {
                Self.put(run.cells, at: run.x, in: &rows[row.y]) {
                    Cell(text: $0, fg: run.fg, bg: run.bg, attributes: run.attributes, link: run.link)
                }
            }
        }
    }

    /// A pane's screen, whole.
    init(cols: Int, rows: Int, _ lines: [Core.Row]) {
        (self.cols, self.rows) = (cols, Self.blank(cols, rows))
        _ = take(lines)
    }

    /// Takes the rows of a pane's screen that changed; gives which they are.
    mutating func take(_ lines: [Core.Row]) -> IndexSet {
        var changed = IndexSet()
        for line in lines where rows.indices.contains(line.row) {
            rows[line.row] = Self.row(line, cols: cols)
            changed.insert(line.row)
        }
        return changed
    }

    /// A row of a pane's, its screen's or its history's.
    static func row(_ line: Core.Row, cols: Int) -> [Cell] {
        var row = [Cell](repeating: .blank, count: cols)
        for run in line.runs {
            let attributes = run.styles.reduce(into: Attributes()) { $0.formUnion($1.attributes) }
            let (fg, bg) = (run.foreground.cell, run.background.cell)
            put(run.cells, at: run.col, in: &row) {
                Cell(text: $0, fg: fg, bg: bg, attributes: attributes, link: run.link)
            }
        }
        return row
    }

    private static func blank(_ cols: Int, _ rows: Int) -> [[Cell]] {
        Array(repeating: Array(repeating: .blank, count: cols), count: rows)
    }

    private static func put(
        _ texts: [String], at col: Int, in row: inout [Cell], as cell: (String) -> Cell
    ) {
        for (offset, text) in texts.enumerated() where row.indices.contains(col + offset) {
            row[col + offset] = cell(text)
        }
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

    public subscript(col: Int, row: Int) -> Cell? {
        guard rows.indices.contains(row), rows[row].indices.contains(col) else { return nil }
        return rows[row][col]
    }
}

extension Core.Color {
    var cell: CellColor {
        switch self {
        case .standard: .standard
        case .index(let index): .index(index)
        case .rgb(let parts): parts.count == 3 ? .rgb(parts[0], parts[1], parts[2]) : .standard
        }
    }
}

extension Core.Style {
    fileprivate var attributes: Attributes {
        switch self {
        case .bold: .bold
        case .dim: .dim
        case .italic: .italic
        case .underlined: .underlined
        // The app blinks nothing but the cursor.
        case .blinking: []
        case .reversed: .reversed
        case .hidden: .hidden
        case .crossedOut: .crossedOut
        }
    }
}
