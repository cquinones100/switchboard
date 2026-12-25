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
        public var needsYou: Bool { [Core.Parts.needs, Core.Parts.elsewhere].contains(group.key) }
        /// Whether its rows name their repository.
        public var namesRepository: Bool { group.key == Core.Parts.elsewhere }
        /// The repositories under Other repos, for its heading.
        public var repositories: [String] {
            if group.key != Core.Parts.others { return [] }
            var names: [String] = []
            for name in tabs.compactMap(\.repository) where !names.contains(name) { names.append(name) }
            return names
        }
    }

    public struct Share: Equatable {
        public let its: Int
        public let all: Int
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
    /// The repository each session is filtered to.
    public private(set) var filters: [String: RepositoryFilter]
    /// How many tabs of the session a filter lists are its repository's, and
    /// how many there are.
    public private(set) var share = Share(its: 0, all: 0)
    /// How many reminders to come it leaves out, as Settings says.
    public private(set) var leftOut = 0
    /// What the server sent, and its tabs as they are grouped here.
    private var parts = Core.Parts()
    private var filed = Core.Parts()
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
            if its.group == tab.group { return its }
            let elsewhere = [Core.Parts.elsewhere, Core.Parts.others]
            return switch its.group {
            case Self.waiting, Core.Parts.others: nil
            // Its reminder done with, it stays while it is another's.
            case Core.Parts.elsewhere: elsewhere.contains(tab.group) ? its : nil
            default: tab.group == Self.waiting ? nil : its
            }
        }

        /// Holds a tab where it is now, after all the others.
        mutating func hold(_ tab: Core.Tab) {
            places[tab.id] = Place(group: tab.group, at: (places.values.map(\.at).max() ?? 0) + 1)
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

    public init(folded: Set<String> = [], filters: [String: RepositoryFilter] = [:]) {
        (self.folded, self.filters) = (folded, filters)
    }

    public mutating func hold(_ parts: Core.Parts, front: Core.TabId?) {
        // A tab filed under a group yet to come is listed with it, said next.
        let known = Set(parts.groups.map(\.key))
        if parts.tabs.values.allSatisfy({ known.contains($0.group) }) { self.parts = parts }
        self.front = front
        hold(parts.restart)
        file()
        awaited.map { reveal($0) }
        list()
    }

    // MARK: Its repository

    /// The session of the tab in front.
    private var session: String? {
        (front.flatMap { parts.tabs[$0] } ?? parts.tabs.values.min { $0.number < $1.number })?.session
    }

    /// The repository it is filtered to.
    public var repository: String? { session.flatMap { filters[$0]?.repository } }

    /// Its name, told from another of the session's of the same name.
    public var repositoryName: String? {
        repository.map { Repositories(of: parts.tabs.values.filter { $0.session == session }).title(of: $0) }
    }

    /// Filters it to a repository, or to none.
    public mutating func filter(to repository: String?) {
        guard let session else { return }
        filters[session, default: RepositoryFilter()].set(repository)
        file()
        if held != nil { held = Held(filed) }
        list()
    }

    /// The list of the session's repositories, given the tabs last in front.
    public func repositories(fronted: [Core.TabId]) -> OptionsMenu {
        let its = parts.tabs.values.filter { $0.session == session }
        let recent = session.flatMap { filters[$0]?.recent } ?? []
        return Repositories(of: its, recent: recent, fronted: fronted).menu(now: repository)
    }

    /// Groups the tabs by the filter, without the reminders it leaves out,
    /// each of which has no place held for when it is due.
    private mutating func file() {
        let out = parts.tabs.values.filter(parts.isLeftOut)
        var its = parts
        for tab in out {
            its.tabs[tab.id] = nil
            held?.places[tab.id] = nil
        }
        filed = its.filed(under: repository)
        // One that comes due is held there, so that seeing it, which does with
        // its reminder, doesn't fold it away under Other repos.
        for tab in filed.tabs(in: Core.Parts.elsewhere) where held?.place(of: tab) == nil { held?.hold(tab) }
        leftOut = out.count { $0.session == session }
        let listed = its.tabs.values.filter { $0.session == session }
        share = Share(its: listed.count { $0.repositoryKey == repository }, all: listed.count)
        let names = Repositories(of: parts.tabs.values.filter { $0.session == session })
        for tab in listed {
            guard let key = tab.repositoryKey, names.isShared(key) else { continue }
            filed.tabs[tab.id]?.repository = names.title(of: key)
        }
    }

    private func isFolded(_ group: String) -> Bool {
        group == Core.Parts.others ? session.flatMap { filters[$0]?.isOpen } != true : folded.contains(group)
    }

    private mutating func set(_ group: String, isFolded: Bool, in session: String?) {
        if group == Core.Parts.others {
            session.map { filters[$0]?.isOpen = !isFolded }
        } else if isFolded {
            folded.insert(group)
        } else {
            folded.remove(group)
        }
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
        let session = session
        let terms = (filter?.text ?? "").lowercased().split(whereSeparator: \.isWhitespace)
        let groups = held?.groups(with: filed.groups) ?? filed.groups
        sections = groups.compactMap { group in
            let tabs = tabs(in: group.key).filter { tab in
                tab.session == session && terms.allSatisfy { tab.name.lowercased().contains($0) }
            }
            let isFolded = filter == nil && isFolded(group.key)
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
        guard let held else { return filed.tabs(in: group) }
        let its = filed.tabs.values.filter { (held.place(of: $0)?.group ?? $0.group) == group }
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
        held = held ?? Held(filed)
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
            if isFolded(group) { fold(group) }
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
        let isUnfolding = isFolded(group)
        set(group, isFolded: !isUnfolding, in: session)
        list()
        if isUnfolding, chosen == .group(group), let first = sections.first(where: { $0.id == group })?.tabs.first {
            chosen = .tab(first.id)
        }
        return landed(from: before)
    }

    /// Unfolds the group of a tab gone to, one just opened once it is listed.
    public mutating func reveal(_ tab: Core.TabId) {
        awaited = parts.tabs[tab] == nil ? tab : nil
        // It may be of another session, whose filter is its own.
        guard let its = parts.tabs[tab], !parts.isLeftOut(its),
            let group = parts.filed(under: filters[its.session]?.repository).tabs[tab]?.group
        else { return }
        set(group, isFolded: false, in: its.session)
        list()
    }
}
