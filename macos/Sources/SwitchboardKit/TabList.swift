import Foundation

/// The list of tabs at the window's left, by number, the panes of the one in
/// front under it, so one opened elsewhere can be put on the screen. While it
/// has the keys one row is chosen, and Return goes there.
public struct TabList: Equatable {
    public enum Row: Hashable {
        case tab(Core.TabId)
        case pane(Core.PaneId, of: Core.TabId)
    }

    public enum Does: Equatable {
        case notIts, moved, leave
        case go(Core.TabId, Core.PaneId?)
        case takeOff(Core.PaneId)
        /// Opens the menu of a tab.
        case menu(Core.TabId)
    }

    public private(set) var rows: [Row] = []
    /// `nil` while it hasn't the keys.
    public private(set) var chosen: Row?

    public init() {}

    public mutating func hold(_ tabs: [Core.Tab], front: Core.TabId?) {
        let at = chosen.flatMap { rows.firstIndex(of: $0) }
        rows = tabs.flatMap { tab -> [Row] in
            let panes = tab.id == front && tab.panes.count > 1 ? tab.panes : []
            return [Row.tab(tab.id)] + panes.map { Row.pane($0, of: tab.id) }
        }
        guard let chosen, !rows.contains(chosen) else { return }
        self.chosen = rows.isEmpty ? nil : rows[min(at ?? 0, rows.count - 1)]
    }

    public mutating func takeKeys(at front: Core.TabId?) {
        chosen = front.map(Row.tab).flatMap { rows.contains($0) ? $0 : nil } ?? rows.first
    }

    public mutating func leave() { chosen = nil }

    /// What the row chosen lists.
    public var on: On? {
        switch chosen {
        case .tab(let tab): On(tab: tab, pane: nil)
        case .pane(let pane, let tab): On(tab: tab, pane: pane)
        case nil: nil
        }
    }

    public mutating func press(_ key: Key) -> Does {
        guard let chosen, let at = rows.firstIndex(of: chosen) else { return .notIts }
        let last = rows.count - 1
        switch (key.code, key.mods) {
        case (.char("j"), Mods()), (.named("Down"), Mods()), (.char("n"), Mods(ctrl: true)):
            self.chosen = rows[min(at + 1, last)]
        case (.char("k"), Mods()), (.named("Up"), Mods()), (.char("p"), Mods(ctrl: true)):
            self.chosen = rows[max(at - 1, 0)]
        case (.char("g"), Mods()), (.named("Home"), Mods()): self.chosen = rows[0]
        case (.char("G"), _), (.named("End"), Mods()): self.chosen = rows[last]
        case (.named("Enter"), Mods()), (.char(" "), Mods()): return Self.go(chosen)
        case (.char("x"), Mods()):
            guard case .pane(let pane, _) = chosen else { return .moved }
            return .takeOff(pane)
        case (.char("m"), Mods()), (.function(10), Mods(shift: true)):
            switch chosen {
            case .tab(let tab), .pane(_, of: let tab): return .menu(tab)
            }
        case (.named("Esc"), Mods()), (.char("q"), Mods()): return .leave
        default: return .notIts
        }
        return .moved
    }

    public static func go(_ row: Row) -> Does {
        switch row {
        case .tab(let tab): .go(tab, nil)
        case .pane(let pane, let tab): .go(tab, pane)
        }
    }
}
