import Foundation

/// A pane's screen as the core protocol keeps it: whole at first and as it
/// changes size, else by the rows that changed.
public struct PaneGrid: Equatable {
    public let pane: Core.PaneId
    public private(set) var cells: Cells
    /// Whether each row's line goes on in the next.
    public private(set) var wraps: [Bool]
    public private(set) var cursor: Core.Cursor?
    public private(set) var pictures: [Core.Placed]
    public private(set) var takesMouse: Bool
    public private(set) var wheelAsArrows: Bool
    /// How many rows of history are above it.
    public private(set) var history: Int

    public var cols: Int { cells.cols }
    public var rows: Int { cells.rows.count }

    init(_ grid: Core.Grid) {
        pane = grid.pane
        cells = Cells(cols: grid.cols, rows: grid.rows, grid.lines)
        wraps = Array(repeating: false, count: grid.rows)
        (cursor, pictures, history) = (grid.cursor, grid.pictures, grid.history)
        (takesMouse, wheelAsArrows) = (grid.takesMouse, grid.wheelAsArrows)
        wrap(grid.lines)
    }

    /// Takes what changed; gives the rows that did.
    mutating func take(_ change: Core.GridChange) -> IndexSet {
        (cursor, pictures, history) = (change.cursor, change.pictures, change.history)
        (takesMouse, wheelAsArrows) = (change.takesMouse, change.wheelAsArrows)
        wrap(change.lines)
        return cells.take(change.lines)
    }

    private mutating func wrap(_ lines: [Core.Row]) {
        for line in lines where wraps.indices.contains(line.row) { wraps[line.row] = line.wraps }
    }
}

extension Key {
    /// The key as the core protocol's input names it.
    var core: (code: Core.KeyCode, held: Core.Held) {
        let held = Core.Held(shift: mods.shift, alt: mods.alt, ctrl: mods.ctrl)
        switch code {
        case .char(let scalar): return (.char(String(Character(scalar))), held)
        case .function(let number): return (.f(number), held)
        case .named(let name):
            // `PageUp` is `page_up` there.
            let words = name.enumerated().map { at, letter in
                (at > 0 && letter.isUppercase ? "_" : "") + letter.lowercased()
            }
            return (.named(words.joined()), held)
        }
    }
}

extension Mouse {
    public var core: Core.Mouse {
        let button: Core.Mouse.Button =
            switch self.button {
            case .left: .left
            case .middle: .middle
            case .right: .right
            case .none: .none
            case .wheelUp: .wheelUp
            case .wheelDown: .wheelDown
            case .wheelLeft: .wheelLeft
            case .wheelRight: .wheelRight
            }
        let kind: Core.Mouse.Kind =
            switch self.kind {
            case .press: .press
            case .release: .release
            case .drag: .drag
            case .move: .move
            }
        return Core.Mouse(
            kind: kind, button: button, col: col, row: row,
            held: Core.Held(shift: mods.shift, alt: mods.alt, ctrl: mods.ctrl))
    }
}
