import Foundation

/// How a tab's panes are put on the app's screen: which of them, split
/// beside and above one another by shares of the room, the one with the keys,
/// and whether that one has the room alone. It is the app's own, whatever a
/// terminal shows of the tab, and a pane taken off it goes on running.
public struct Arrangement: Codable, Equatable {
    public enum Side: String, Decodable {
        case left = "Left", right = "Right", up = "Up", down = "Down"

        var isAcross: Bool { self == .left || self == .right }
        var isBefore: Bool { self == .left || self == .up }
        var opposite: Side {
            switch self {
            case .left: .right
            case .right: .left
            case .up: .down
            case .down: .up
            }
        }
    }

    /// Where a pane opened goes (src/mux/native/wire.rs's `Place`).
    public enum Place: Decodable, Equatable {
        /// Taking a share of the room the two have, or half; a tool may
        /// stand in for the pane it is beside.
        case beside(Core.PaneId, Side, share: Double? = nil, standsIn: Bool = false)
        /// In a pane's place, which has it back once this one closes.
        case instead(Core.PaneId)

        /// The pane it opens by.
        var of: Core.PaneId {
            switch self {
            case .beside(let of, _, _, _), .instead(let of): of
            }
        }

        private enum Name: String, CodingKey { case Beside, Instead }
        private struct At: Decodable {
            let of: Core.PaneId
            let side: Side?
            let percent: Double?
            let stands_in: Bool?
        }

        public init(from decoder: Decoder) throws {
            let named = try decoder.container(keyedBy: Name.self)
            if let at = try named.decodeIfPresent(At.self, forKey: .Beside) {
                self = .beside(at.of, at.side ?? .right, share: at.percent.map { $0 / 100 }, standsIn: at.stands_in == true)
            } else {
                self = .instead(try named.decode(At.self, forKey: .Instead).of)
            }
        }
    }

    private indirect enum Node: Codable, Equatable {
        case pane(Core.PaneId)
        /// Side by side, or one above the other.
        case split(across: Bool, [Share])

        var panes: [Core.PaneId] {
            switch self {
            case .pane(let pane): [pane]
            case .split(_, let parts): parts.flatMap(\.node.panes)
            }
        }
    }

    private struct Share: Codable, Equatable {
        var share: Double
        var node: Node
    }

    /// The gap between two parts, which a drag moves.
    public struct Divider: Equatable {
        public let rect: CGRect
        public let isAcross: Bool
        /// The split it is in and the part before it.
        fileprivate let path: [Int]
        /// The room the split's parts share.
        fileprivate let room: CGFloat
    }

    private var root: Node?
    public private(set) var focused: Core.PaneId?
    private var last: Core.PaneId?
    public private(set) var isZoomed = false
    /// The pane each tool stands in for, which may be back beside it.
    private var standsFor: [Core.PaneId: Core.PaneId] = [:]

    public static let gap = 10.0
    /// The least of a pane's room a drag or a key leaves it.
    private static let least = 90.0

    public init() {}

    public var panes: [Core.PaneId] { root?.panes ?? [] }

    /// The panes in view: one alone while it is zoomed.
    public var shown: [Core.PaneId] { isZoomed ? focused.map { [$0] } ?? [] : panes }

    // MARK: What is on the screen

    public mutating func focus(_ pane: Core.PaneId) {
        if !panes.contains(pane) {
            if let tool = tool(inPlaceOf: pane) {
                replace(tool, by: pane)
            } else {
                insert(pane, .right, of: focused)
            }
        }
        if focused == pane { return }
        // The pane beside a zoomed one is gone to in view.
        isZoomed = false
        (last, focused) = (focused, pane)
    }

    /// Puts a pane opened on the screen, where one there stays.
    public mutating func show(_ pane: Core.PaneId, _ place: Place) {
        if panes.contains(pane) { return }
        isZoomed = false
        switch place {
        case .beside(let of, let side, let share, let standsIn):
            if standsIn { standsFor[pane] = of }
            insert(pane, side, of: panes.contains(of) ? of : focused, share: share ?? 0.5)
        case .instead(let of):
            standsFor[pane] = of
            if panes.contains(of) { replace(of, by: pane) } else { insert(pane, .right, of: focused) }
        }
    }

    /// The tool on the screen in a pane's place, or in that of a tool there.
    public func tool(inPlaceOf pane: Core.PaneId) -> Core.PaneId? {
        if panes.contains(pane) { return nil }
        return panes.first { tool in
            var at = tool
            for _ in standsFor {
                guard let of = standsFor[at] else { return false }
                if of == pane { return true }
                at = of
            }
            return false
        }
    }

    /// Takes a pane off the screen; the only one stays.
    public mutating func takeOff(_ pane: Core.PaneId) {
        if panes.count > 1 { remove(pane) }
    }

    /// Holds it to the panes there are, a tool that closed giving its pane's
    /// place back, and one never arranged showing `first`.
    mutating func hold(to isThere: (Core.PaneId) -> Bool, first: Core.PaneId?) {
        for pane in panes where !isThere(pane) {
            if let of = standsFor[pane], isThere(of), !panes.contains(of) {
                replace(pane, by: of)
            } else {
                remove(pane)
            }
        }
        standsFor = standsFor.filter { isThere($0.key) && isThere($0.value) }
        if root == nil, let first { insert(first, .right, of: nil) }
        if focused.map(panes.contains) != true { focused = last.flatMap { panes.contains($0) ? $0 : nil } ?? panes.first }
        if last.map(panes.contains) != true { last = nil }
    }

    /// The pane a tool stands in for beside it, on its left, or the tool
    /// alone again.
    public mutating func putBeside(_ isBeside: Bool) {
        guard let focused else { return }
        let tool = standsFor[focused] == nil ? standsFor.first { $0.value == focused }?.key : focused
        guard let tool, let of = standsFor[tool], panes.contains(tool), panes.contains(of) != isBeside
        else { return }
        if isBeside { insert(of, .left, of: tool) } else { remove(of) }
    }

    private mutating func replace(_ pane: Core.PaneId, by other: Core.PaneId) {
        func replaced(_ node: Node) -> Node {
            switch node {
            case .pane(let its): .pane(its == pane ? other : its)
            case .split(let across, let parts):
                .split(across: across, parts.map { Share(share: $0.share, node: replaced($0.node)) })
            }
        }
        root = root.map(replaced)
        if focused == pane { focused = other }
        if last == pane { last = other }
    }

    private mutating func insert(_ pane: Core.PaneId, _ side: Side, of: Core.PaneId?, share: Double = 0.5) {
        let share = min(max(share, 0.1), 0.9)
        guard let root, let of else {
            // With no pane named, beside them all.
            self.root = root.map { Self.pair($0, .pane(pane), side, share) } ?? .pane(pane)
            focused = focused ?? pane
            return
        }
        func inserted(_ node: Node) -> Node {
            guard case .split(let across, var parts) = node else {
                return node == .pane(of) ? Self.pair(node, .pane(pane), side, share) : node
            }
            if across == side.isAcross, let at = parts.firstIndex(where: { $0.node == .pane(of) }) {
                let whole = parts[at].share
                parts[at].share = whole * (1 - share)
                parts.insert(Share(share: whole * share, node: .pane(pane)), at: side.isBefore ? at : at + 1)
                return .split(across: across, parts)
            }
            return .split(across: across, parts.map { Share(share: $0.share, node: inserted($0.node)) })
        }
        self.root = inserted(root)
    }

    private static func pair(_ one: Node, _ other: Node, _ side: Side, _ share: Double) -> Node {
        let parts = [Share(share: 1 - share, node: one), Share(share: share, node: other)]
        return .split(across: side.isAcross, side.isBefore ? parts.reversed() : parts)
    }

    private mutating func remove(_ pane: Core.PaneId) {
        func left(_ node: Node) -> Node? {
            guard case .split(let across, let parts) = node else {
                return node == .pane(pane) ? nil : node
            }
            let kept = parts.compactMap { part in left(part.node).map { Share(share: part.share, node: $0) } }
            if kept.count < 2 { return kept.first?.node }
            let whole = kept.reduce(0) { $0 + $1.share }
            return .split(across: across, kept.map { Share(share: $0.share / whole, node: $0.node) })
        }
        root = root.flatMap(left)
        if focused == pane {
            focused = last.flatMap { panes.contains($0) ? $0 : nil } ?? panes.first
        }
        isZoomed = false
        if last == pane || last == focused { last = nil }
    }

    // MARK: Its places

    /// Where each pane in view goes in a room, and the dividers between.
    public func places(in room: CGRect) -> (panes: [Core.PaneId: CGRect], dividers: [Divider]) {
        if isZoomed, let focused { return ([focused: room], []) }
        return unzoomed(in: room)
    }

    private func unzoomed(in room: CGRect) -> (panes: [Core.PaneId: CGRect], dividers: [Divider]) {
        var (panes, dividers): ([Core.PaneId: CGRect], [Divider]) = ([:], [])
        func place(_ node: Node, _ room: CGRect, _ path: [Int]) {
            guard case .split(let across, let parts) = node else {
                if case .pane(let pane) = node { panes[pane] = room }
                return
            }
            let whole = (across ? room.width : room.height) - Self.gap * Double(parts.count - 1)
            var at = across ? room.minX : room.minY
            for (index, part) in parts.enumerated() {
                let isLast = index == parts.count - 1
                let end = across ? room.maxX : room.maxY
                let size = isLast ? end - at : (whole * part.share).rounded()
                let rect = { (from: CGFloat, size: CGFloat) in
                    across
                        ? CGRect(x: from, y: room.minY, width: max(0, size), height: room.height)
                        : CGRect(x: room.minX, y: from, width: room.width, height: max(0, size))
                }
                place(part.node, rect(at, size), path + [index])
                at += size
                if isLast { break }
                dividers.append(
                    Divider(rect: rect(at, Self.gap), isAcross: across, path: path + [index], room: whole))
                at += Self.gap
            }
        }
        if let root { place(root, room, []) }
        return (panes, dividers)
    }

    /// The pane on a side of the one with the keys, nearest its middle, one
    /// a zoomed pane hides too.
    public func neighbor(_ side: Side, in room: CGRect) -> Core.PaneId? {
        let places = unzoomed(in: room).panes
        guard let focused, let from = places[focused] else { return nil }
        let beyond = places.filter { pane, rect in
            if pane == focused { return false }
            return switch side {
            case .left: rect.maxX <= from.minX && rect.maxY > from.minY && rect.minY < from.maxY
            case .right: rect.minX >= from.maxX && rect.maxY > from.minY && rect.minY < from.maxY
            case .up: rect.maxY <= from.minY && rect.maxX > from.minX && rect.minX < from.maxX
            case .down: rect.minY >= from.maxY && rect.maxX > from.minX && rect.minX < from.maxX
            }
        }
        let distance = { (rect: CGRect) in
            side.isAcross
                ? (abs(rect.midX - from.midX), abs(rect.midY - from.midY))
                : (abs(rect.midY - from.midY), abs(rect.midX - from.midX))
        }
        return beyond.min { distance($0.value) < distance($1.value) }?.key
    }

    /// Where moving past the edge on a side comes round to: the pane at the
    /// far one level with most of the one with the keys, the first of equals.
    public func wrapped(_ side: Side, in room: CGRect) -> Core.PaneId? {
        let places = unzoomed(in: room).panes
        guard let focused, let from = places[focused] else { return nil }
        let level = { (rect: CGRect) in
            side.isAcross
                ? min(rect.maxY, from.maxY) - max(rect.minY, from.minY)
                : min(rect.maxX, from.maxX) - max(rect.minX, from.minX)
        }
        let far = atEdge(side.opposite, in: room).filter { $0 != focused && level(places[$0]!) > 0 }
        guard var best = far.first else { return nil }
        for pane in far where level(places[pane]!) > level(places[best]!) { best = pane }
        return best
    }

    /// The panes along a side, from the top or the left.
    private func atEdge(_ side: Side, in room: CGRect) -> [Core.PaneId] {
        let places = unzoomed(in: room).panes
        let isThere = { (rect: CGRect) in
            switch side {
            case .left: rect.minX <= room.minX + 1
            case .right: rect.maxX >= room.maxX - 1
            case .up: rect.minY <= room.minY + 1
            case .down: rect.maxY >= room.maxY - 1
            }
        }
        return panes.filter { places[$0].map(isThere) == true }
    }

    // MARK: Moving around it

    /// Comes in from the left of them all, to the pane there last gone to.
    public mutating func enterFromLeft(in room: CGRect) {
        let edge = atEdge(.left, in: room)
        guard !isZoomed, let focused, !edge.contains(focused) else { return }
        if let pane = last.flatMap({ edge.contains($0) ? $0 : nil }) ?? edge.first { focus(pane) }
    }

    public mutating func focusNext() {
        guard let focused, let at = panes.firstIndex(of: focused) else { return }
        focus(panes[(at + 1) % panes.count])
    }

    public mutating func focusLast() { if let last { focus(last) } }

    public mutating func zoom() { isZoomed = !isZoomed && panes.count > 1 }

    /// Moves a divider by some points.
    public mutating func move(_ divider: Divider, by points: CGFloat) {
        guard divider.room > 0, let at = divider.path.last else { return }
        func moved(_ node: Node, _ path: ArraySlice<Int>) -> Node {
            guard case .split(let across, var parts) = node, let index = path.first,
                parts.indices.contains(index)
            else { return node }
            if path.count > 1 {
                parts[index].node = moved(parts[index].node, path.dropFirst())
            } else if parts.indices.contains(at + 1) {
                let both = parts[at].share + parts[at + 1].share
                let least = min(Self.least / divider.room, both / 2)
                let share = min(max(parts[at].share + points / divider.room, least), both - least)
                (parts[at].share, parts[at + 1].share) = (share, both - share)
            }
            return .split(across: across, parts)
        }
        root = root.map { moved($0, divider.path[...]) }
    }

    /// Moves the edge of the pane with the keys toward a side, as tmux's
    /// resize keys do: the one on its right or under it, else the other.
    public mutating func resize(_ side: Side, by points: CGFloat, in room: CGRect) {
        let (places, dividers) = places(in: room)
        guard let focused, let its = places[focused] else { return }
        let beside = dividers.filter { $0.isAcross == side.isAcross && $0.rect.insetBy(dx: -1, dy: -1).intersects(its) }
        let after = beside.first { side.isAcross ? $0.rect.minX >= its.maxX - 1 : $0.rect.minY >= its.maxY - 1 }
        guard let divider = after ?? beside.first else { return }
        move(divider, by: side.isBefore ? -points : points)
    }

    /// Gives every part of a split as much as the others.
    public mutating func evenOut() {
        func evened(_ node: Node) -> Node {
            guard case .split(let across, let parts) = node else { return node }
            return .split(
                across: across, parts.map { Share(share: 1 / Double(parts.count), node: evened($0.node)) })
        }
        root = root.map(evened)
    }
}
