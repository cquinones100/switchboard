import Foundation

/// A pane scrolled by the trackpad, a pixel at a time. The server keeps the
/// pane's place in whole rows, one for every client, and gives the rows
/// around it; the app shows the part between two, asking the server to move
/// as each row goes by.
public struct PaneScroll {
    public let pane: Int
    /// The rows last given.
    public private(set) var history: History?
    /// The row at the top of the pane, from its oldest, and how far into it.
    public private(set) var position = 0.0
    /// The row the server was last asked to have at the top.
    private var asked = 0
    /// What was scrolled before the first rows came.
    private var early = 0.0

    public init(pane: Int) { self.pane = pane }

    /// Moves by this many rows, back when positive, as far as the rows given
    /// go; gives what to ask the server to scroll by.
    public mutating func move(back rows: Double) -> Int? {
        guard let history else {
            early += rows
            return nil
        }
        let furthest = history.first + history.given - history.visible
        let bounds = Double(min(history.first, history.live))...Double(max(0, min(furthest, history.live)))
        return go(to: min(max(position - rows, bounds.lowerBound), bounds.upperBound))
    }

    /// Moves to a place between the oldest rows (0) and the live ones (1),
    /// whose rows may be still to come.
    public mutating func move(to share: Double) -> Int? {
        guard let history else { return nil }
        return go(to: min(max(share, 0), 1) * Double(history.live))
    }

    private mutating func go(to place: Double) -> Int? {
        position = place
        let top = Int(place.rounded(.down))
        let rows = asked - top
        asked = top
        return rows == 0 ? nil : rows
    }

    /// Takes the pane's rows as they come; gives what to ask the server to
    /// scroll by. While `isAnswering` an ask, rows at another place are on
    /// the way there; otherwise something else moved the pane, a key or
    /// another client.
    public mutating func take(_ given: History, isAnswering: Bool) -> Int? {
        let isFirst = history == nil
        history = given
        if isFirst {
            (asked, position) = (given.top, Double(given.top))
            defer { early = 0 }
            return move(back: early)
        }
        if !isAnswering { settle() }
        return nil
    }

    /// Goes where the server has the pane, keeping the part of a row.
    public mutating func settle() {
        guard let history, history.top != asked else { return }
        let part = position - position.rounded(.down)
        asked = history.top
        position = min(Double(history.top) + part, Double(history.live))
    }

    /// Whether it is back at the live rows, which the screen itself shows.
    public var isLive: Bool {
        guard let history else { return false }
        return history.top == asked && position >= Double(history.live)
    }
}
