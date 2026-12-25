import Foundation

/// The sidebar at the window's left (board 242): the tabs of the session in
/// front in the server's groups, and under the one in front its panes, so one
/// opened elsewhere can be put on the screen, then the notifications, a line a
/// source, with Switchboard's own restart over them all while there is one.
/// While it has the keys one row is
/// lit, and it is moved through, searched and folded as the terminal's
/// sidebar is.
public struct Sidebar: Equatable {
    public struct Section: Equatable, Identifiable {
        public let group: Core.Group
        public let tabs: [Core.Tab]
        public let isFolded: Bool

        public var id: String { group.key }
        /// Whether its tabs wait on you.
        public var needsYou: Bool { group.key == Core.Parts.needs }
    }

    public enum Row: Hashable {
        case group(String)
        case tab(Core.TabId)
        case pane(Core.PaneId, of: Core.TabId)
        /// The notifications of a source, by its name.
        case notices(String)
        case restart
    }

    public enum Does: Equatable {
        case notIts, moved, leave
        case go(Core.TabId, Core.PaneId?)
        /// Brings the tab moved onto to the front, or a pane in it, the keys
        /// staying in the sidebar.
        case bring(Core.TabId, Core.PaneId?)
        case takeOff(Core.PaneId)
        /// Opens mission control's Notifications on one of them.
        case notifications(Core.ItemId)
        /// Opens the menu of a tab, going to it chosen or what comes first.
        case menu(Core.TabId, toGo: Bool)
        /// Opens the steps of the restart, or closes them.
        case restart
    }

    public private(set) var sections: [Section] = []
    public private(set) var notices: [Core.Parts.NoticeLine] = []
    public private(set) var rows: [Row] = []
    /// Switchboard's restart, unless its row is hidden.
    public private(set) var restart: Core.Restart?
    /// Whether its steps are open beside its row.
    public private(set) var areStepsOpen = false
    /// The one hidden while it goes, by when it began.
    private var hidden: Core.Millis?
    private var latest: Core.Restart?
    public private(set) var hasKeys = false
    /// The row lit, while it has the keys.
    public private(set) var chosen: Row?
    /// What "Find a tab" holds while it is typed in.
    public private(set) var filter: TypedLine?
    /// The groups folded, by their keys.
    public private(set) var folded: Set<String>
    private var parts = Core.Parts()
    /// The groups, and each tab's group and place, held while it has the
    /// keys: going to a tab marks it seen, which would move it from under
    /// the lit row (src/sidebar/model.rs's `grouped`).
    private var held: Held?
    private var front: Core.TabId?
    /// A tab gone to that isn't listed yet.
    private var awaited: Core.TabId?

    private struct Held: Equatable {
        /// The group of the tabs waiting on another, which hold no place.
        static let waiting = "waiting"

        struct Place: Equatable {
            let group: String
            let at: Int
        }

        let groups: [Core.Group]
        var places: [Core.TabId: Place]

        init(_ parts: Core.Parts) {
            groups = parts.groups
            let tabs = parts.groups.flatMap { parts.tabs(in: $0.key) }
            places = Dictionary(uniqueKeysWithValues: tabs.enumerated().map { ($1.id, Place(group: $1.group, at: $0)) })
        }

        func place(of tab: Core.Tab) -> Place? {
            guard let its = places[tab.id] else { return nil }
            return [its.group, tab.group].contains(Self.waiting) && its.group != tab.group ? nil : its
        }

        /// The groups there are now, with those emptied since where they were.
        func groups(with now: [Core.Group]) -> [Core.Group] {
            var all = now
            for (i, group) in groups.enumerated() where !all.contains(where: { $0.key == group.key }) {
                let before = groups[..<i].last.flatMap { last in all.firstIndex { $0.key == last.key } }
                all.insert(group, at: before.map { $0 + 1 } ?? 0)
            }
            return all
        }
    }

    public init(folded: Set<String> = []) { self.folded = folded }

    public mutating func hold(_ parts: Core.Parts, front: Core.TabId?) {
        // A tab filed under a group yet to come is listed with it, said next.
        let known = Set(parts.groups.map(\.key))
        if parts.tabs.values.allSatisfy({ known.contains($0.group) }) { self.parts = parts }
        self.front = front
        hold(parts.restart)
        awaited.map { reveal($0) }
        list()
    }

    // MARK: Switchboard's restart

    /// Its steps close as it ends, and its row comes back to say how.
    private mutating func hold(_ now: Core.Restart?) {
        if now?.started != latest?.started || now?.isGoing != latest?.isGoing { areStepsOpen = false }
        latest = now
        restart = now?.isGoing == true && now?.started == hidden ? nil : now
    }

    /// Opens its steps, its row back if it was hidden; one just made has none.
    public mutating func openSteps() {
        (hidden, restart) = (nil, latest)
        areStepsOpen = restart?.steps.isEmpty == false
        list()
    }

    /// Closes them: whether they said why it failed, which is then read.
    public mutating func closeSteps() -> Bool {
        defer { areStepsOpen = false }
        return areStepsOpen && restart?.hasFailed == true
    }

    /// Takes its row away while it goes.
    public mutating func hideRestart() {
        guard let latest, latest.isGoing else { return }
        hidden = latest.started
        hold(latest)
        areStepsOpen = false
        list()
    }

    private mutating func list() {
        let at = chosen.flatMap { rows.firstIndex(of: $0) }
        let session = (front.flatMap { parts.tabs[$0] } ?? parts.tabs.values.min { $0.number < $1.number })?.session
        let terms = (filter?.text ?? "").lowercased().split(whereSeparator: \.isWhitespace)
        let groups = held?.groups(with: parts.groups) ?? parts.groups
        sections = groups.compactMap { group in
            let tabs = tabs(in: group.key).filter { tab in
                tab.session == session && terms.allSatisfy { tab.name.lowercased().contains($0) }
            }
            let isFolded = filter == nil && folded.contains(group.key)
            return tabs.isEmpty ? nil : Section(group: group, tabs: tabs, isFolded: isFolded)
        }
        notices = parts.noticeLines
        rows = sections.flatMap { section -> [Row] in
            if filter != nil { return section.tabs.map { .tab($0.id) } }
            let tabs = section.isFolded ? [] : section.tabs
            return [.group(section.id)] + tabs.flatMap { tab in [.tab(tab.id)] + panes(of: tab).map { .pane($0, of: tab.id) } }
        }
        // Finding a tab goes through the tabs alone.
        if filter == nil {
            rows += notices.map { .notices($0.id) }
            if restart != nil { rows.insert(.restart, at: 0) }
        }
        guard let chosen, !rows.contains(chosen) else { return }
        self.chosen = heading(over: chosen) ?? (rows.isEmpty ? nil : rows[min(at ?? 0, rows.count - 1)])
    }

    /// The tabs of a group in its order, those held there first.
    private func tabs(in group: String) -> [Core.Tab] {
        guard let held else { return parts.tabs(in: group) }
        let its = parts.tabs.values.filter { (held.place(of: $0)?.group ?? $0.group) == group }
        return its.sorted { one, other in
            switch (held.place(of: one), held.place(of: other)) {
            case (let one?, let other?): one.at < other.at
            case (_?, nil): true
            case (nil, _?): false
            case (nil, nil): one.place < other.place
            }
        }
    }

    /// The panes listed under a tab: those of the one in front, with more
    /// than one.
    public func panes(of tab: Core.Tab) -> [Core.PaneId] {
        tab.id == front && tab.panes.count > 1 && filter == nil ? tab.panes : []
    }

    /// The heading of the folded group a row is in.
    private func heading(over row: Row) -> Row? {
        guard let tab = Self.tab(of: row), let its = section(of: tab), its.isFolded else { return nil }
        return .group(its.id)
    }

    private func section(of tab: Core.TabId) -> Section? {
        sections.first { $0.tabs.contains { $0.id == tab } }
    }

    private static func tab(of row: Row) -> Core.TabId? {
        switch row {
        case .group, .notices, .restart: nil
        case .tab(let tab), .pane(_, let tab): tab
        }
    }

    // MARK: Its keys

    /// Gives it the keys, on the row of the tab in front.
    public mutating func takeKeys() {
        holdStill()
        let its = front.map(Row.tab)
        chosen = its.flatMap { rows.contains($0) ? $0 : heading(over: $0) } ?? rows.first
    }

    /// Takes them back, every tab listed again.
    public mutating func leave() {
        (hasKeys, chosen) = (false, nil)
        if filter == nil && held == nil { return }
        (filter, held) = (nil, nil)
        list()
    }

    /// Holds a tab no more, whose status is being set by hand: it moves to
    /// the group you file it under.
    public mutating func letGo(_ tab: Core.TabId) {
        held?.places[tab] = nil
        list()
    }

    private mutating func holdStill() {
        hasKeys = true
        held = held ?? Held(parts)
    }

    /// What is typed goes in "Find a tab", the tab it was on lit until then,
    /// or the one in front.
    public mutating func find() {
        holdStill()
        if filter != nil { return }
        let tab = chosen.flatMap(Self.tab) ?? front
        filter = TypedLine()
        list()
        chosen = tab.map(Row.tab).flatMap { rows.contains($0) ? $0 : nil } ?? rows.first
    }

    public mutating func paste(_ line: String) -> Does {
        guard var typed = filter else { return .moved }
        let before = chosen
        for key in KeyMap.keys(typing: line) { _ = typed.take(key) }
        search(typed)
        return landed(from: before)
    }

    /// Lists what matches, its first tab lit.
    private mutating func search(_ typed: TypedLine) {
        let isSame = filter?.text == typed.text
        filter = typed
        list()
        if !isSame { chosen = rows.first }
    }

    private mutating func stopFinding() {
        filter = nil
        list()
        chosen = chosen ?? rows.first
    }

    /// What the row lit lists.
    public var on: On? {
        switch chosen {
        case .tab(let tab): On(tab: tab, pane: nil)
        case .pane(let pane, let tab): On(tab: tab, pane: pane)
        case .group, .notices, .restart, nil: nil
        }
    }

    public mutating func press(_ key: Key) -> Does {
        guard hasKeys else { return .notIts }
        let before = chosen
        let does = take(key)
        return does == .moved ? landed(from: before) : does
    }

    /// What moving to the row lit does: a tab's or a pane's comes to the front.
    private func landed(from before: Row?) -> Does {
        guard chosen != before, let on else { return .moved }
        return .bring(on.tab, on.pane)
    }

    private mutating func take(_ key: Key) -> Does {
        switch (key.code, key.mods) {
        case (.named("Down"), Mods()), (.char("n"), Mods(ctrl: true)): return move(1)
        case (.named("Up"), Mods()), (.char("p"), Mods(ctrl: true)): return move(-1)
        case (.function(10), Mods(shift: true)): return menu(toGo: false)
        default: break
        }
        if var typed = filter {
            switch key {
            case Key(.named("Esc")): stopFinding()
            case Key(.named("Enter")):
                if let chosen { return go(chosen) }
                stopFinding()
            default: if typed.take(key) { search(typed) }
            }
            return .moved
        }
        switch (key.code, key.mods) {
        case (.char("j"), Mods()): return move(1)
        case (.char("k"), Mods()): return move(-1)
        case (.char("g"), Mods()), (.named("Home"), Mods()): chosen = rows.first
        case (.char("G"), _), (.named("End"), Mods()): chosen = rows.last
        case (.char("/"), _): find()
        case (.named("Esc"), Mods()), (.char("q"), Mods()): return .leave
        case (.named("Enter"), Mods()), (.char(" "), Mods()):
            switch chosen {
            case .group(let group): fold(group)
            case .tab: return menu(toGo: true)
            case .pane, .notices, .restart, nil: return chosen.map(go) ?? .moved
            }
        case (.char("l"), Mods()), (.named("Right"), Mods()):
            guard case .group(let group) = chosen else { return chosen.map(go) ?? .moved }
            if folded.contains(group) { fold(group) }
        case (.char("z"), Mods()):
            if case .group(let group) = chosen {
                fold(group)
            } else if let its = chosen.flatMap(Self.tab).flatMap(section) {
                fold(its.id)
            }
        case (.char("x"), Mods()):
            if case .pane(let pane, _) = chosen { return .takeOff(pane) }
        case (.char("m"), Mods()): return menu(toGo: false)
        default: return .notIts
        }
        return .moved
    }

    private mutating func move(_ by: Int) -> Does {
        if let at = chosen.flatMap({ rows.firstIndex(of: $0) }) {
            chosen = rows[min(max(at + by, 0), rows.count - 1)]
        }
        return .moved
    }

    private func menu(toGo: Bool) -> Does { chosen.flatMap(Self.tab).map { .menu($0, toGo: toGo) } ?? .moved }

    /// What a click on a tab's row, a pane's, a source's or the restart's does.
    public func go(_ row: Row) -> Does {
        switch row {
        case .group: .moved
        case .restart: .restart
        case .tab(let tab): .go(tab, nil)
        case .pane(let pane, let tab): .go(tab, pane)
        case .notices(let source): notices.first { $0.id == source }.map { .notifications($0.newest) } ?? .moved
        }
    }

    // MARK: Its groups

    /// Folds a group or unfolds it, a lit heading's first tab lit once it
    /// shows. While finding, every group is unfolded.
    @discardableResult
    public mutating func fold(_ group: String) -> Does {
        if filter != nil { return .moved }
        let before = chosen
        let isUnfolding = folded.remove(group) != nil
        if !isUnfolding { folded.insert(group) }
        list()
        if isUnfolding, chosen == .group(group), let first = sections.first(where: { $0.id == group })?.tabs.first {
            chosen = .tab(first.id)
        }
        return landed(from: before)
    }

    /// Unfolds the group of a tab gone to, one just opened once it is listed.
    public mutating func reveal(_ tab: Core.TabId) {
        awaited = parts.tabs[tab] == nil ? tab : nil
        guard let group = parts.tabs[tab]?.group, folded.remove(group) != nil else { return }
        list()
    }
}
