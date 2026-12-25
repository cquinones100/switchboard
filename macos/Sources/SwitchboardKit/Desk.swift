import Foundation

/// What the app has in front: a tab of its own, and its own arrangement of
/// each tab's panes. It follows the tabs and panes the server lists, and what
/// the app is told on its native connection, which may come before the server
/// lists the pane it is about.
public struct Desk {
    /// What is kept from one run of the app to the next.
    public struct Kept: Codable, Equatable {
        var front: Core.TabId?
        var arrangements: [Core.TabId: Arrangement]
    }

    public private(set) var front: Core.TabId?
    private var arrangements: [Core.TabId: Arrangement] = [:]
    /// The tabs it had in front before, the last one last.
    private var before: [Core.TabId] = []
    /// What it was told of that isn't listed yet.
    private var awaited: [Core.PaneId: Date] = [:]
    /// How long one is waited for: a program that ends at once takes its
    /// pane with it before it is listed.
    public static let patience: TimeInterval = 3
    private var awaitedTab: Core.TabId?
    /// The tabs something was shown in before they were listed.
    private var awaitedTabs: [Core.TabId: Date] = [:]
    private var tabs: [Core.Tab] = []
    private var panes: [Core.PaneId: Core.Pane] = [:]

    public init(_ kept: Kept? = nil) {
        (front, arrangements) = (kept?.front, kept?.arrangements ?? [:])
    }

    public var kept: Kept { Kept(front: front, arrangements: arrangements) }

    /// The tabs by when they were last in front, the one that is first.
    public var fronted: [Core.TabId] { (front.map { [$0] } ?? []) + before.reversed() }

    public var arrangement: Arrangement? { front.flatMap { arrangements[$0] } }

    /// The tab in front and the pane with the keys.
    public var on: On? {
        front.map { tab in
            let isKnown = { (pane: Core.PaneId) in panes[pane] != nil || awaited[pane] != nil }
            return On(tab: tab, pane: arrangement?.focused.flatMap { isKnown($0) ? $0 : nil })
        }
    }

    /// Follows the tabs, in their order, and the panes there are.
    public mutating func hold(
        _ tabs: [Core.Tab], _ panes: [Core.PaneId: Core.Pane], at now: Date = .now
    ) {
        (self.tabs, self.panes) = (tabs, panes)
        awaited = awaited.filter { panes[$0.key] == nil && now.timeIntervalSince($0.value) < Self.patience }
        awaitedTabs = awaitedTabs.filter { shown in
            !tabs.contains { $0.id == shown.key } && now.timeIntervalSince(shown.value) < Self.patience
        }
        settle()
    }

    private mutating func settle() {
        let isThere = { [tabs] (tab: Core.TabId) in tabs.contains { $0.id == tab } }
        if tabs.isEmpty { return }
        if let tab = awaitedTab, isThere(tab) {
            awaitedTab = nil
            come(to: tab)
        }
        arrangements = arrangements.filter { isThere($0.key) || $0.key == awaitedTab || awaitedTabs[$0.key] != nil }
        before.removeAll { !isThere($0) }
        if front.map(isThere) != true { front = before.popLast() ?? tabs.first?.id }
        for tab in tabs where tab.id == front || arrangements[tab.id] != nil {
            var its = arrangements[tab.id] ?? Arrangement()
            let first = tab.panes.first { panes[$0]?.runsClaude == true } ?? tab.panes.first
            its.hold(
                to: { panes[$0].map { $0.tab == tab.id } ?? (awaited[$0] != nil) }, first: first)
            arrangements[tab.id] = its
        }
    }

    private mutating func come(to tab: Core.TabId) {
        if tab == front { return }
        before.removeAll { $0 == tab }
        front.map { before.append($0) }
        front = tab
    }

    /// Brings a tab to the front, and gives a pane of it the keys.
    public mutating func go(to tab: Core.TabId, _ pane: Core.PaneId? = nil) {
        if tabs.contains(where: { $0.id == tab }) { come(to: tab) } else { awaitedTab = tab }
        if let pane {
            if panes[pane] == nil { awaited[pane] = .now }
            arrangements[tab, default: Arrangement()].focus(pane)
        }
        settle()
    }

    public mutating func show(_ pane: Core.PaneId, of tab: Core.TabId, _ place: Arrangement.Place) {
        if panes[pane] == nil { awaited[pane] = .now }
        // Never shown, the tab has its first pane there as this one opens, or,
        // not listed yet, the one it opens by.
        if arrangements[tab] == nil {
            var first = place.of
            if let its = tabs.first(where: { $0.id == tab }) {
                let old = its.panes.filter { $0 != pane }
                first = old.first { panes[$0]?.runsClaude == true } ?? old.first ?? first
            } else {
                awaitedTabs[tab] = .now
                if panes[first] == nil { awaited[first] = .now }
            }
            arrangements[tab] = Arrangement()
            arrangements[tab]?.focus(first)
        }
        arrangements[tab, default: Arrangement()].show(pane, place)
        settle()
    }

    /// Changes how the tab in front is arranged.
    public mutating func arrange(_ change: (inout Arrangement) -> Void) {
        guard let front, var its = arrangements[front] else { return }
        change(&its)
        arrangements[front] = its
    }
}
