import Foundation

/// The Work map as the app draws it (board 269): each repository with its
/// branches, their PRs and the tabs they are open in as nodes in four
/// columns, linked from left to right, and what is said of the chosen one
/// beside them. Made from the core protocol's `work-map` view.
public struct WorkMap: Equatable {
    public enum Column: Int, CaseIterable {
        case repository, branch, pr, tab

        public var title: String {
            switch self {
            case .repository: "Repositories"
            case .branch: "Branches"
            case .pr: "Pull requests"
            case .tab: "Tabs"
            }
        }

        /// Where its nodes stand, in the map's own points.
        public var left: Double { [18, 192, 370, 546][rawValue] }
        var width: Double { [150, 152, 150, 158][rawValue] }
        var height: Double { self == .repository ? 44 : 38 }
    }

    public enum Tone: Equatable { case plain, repository, needsYou, working, passed, landing, failed }

    public struct Node: Equatable, Identifiable {
        public let id: String
        /// The row it chooses, the first of those it stands for.
        public let row: String
        public let column: Column
        public let title: String
        public let under: String
        public let tone: Tone
        public let frame: CGRect
        /// Every row it stands for: two tabs in one worktree share its branch.
        let rows: [String]
    }

    public struct Link: Equatable, Identifiable {
        public let from: String
        public let to: String
        public let start: CGPoint
        public let end: CGPoint
        public var id: String { "\(from) \(to)" }
    }

    static let width = 722.0
    private static let top = 36.0
    private static let pitch = 48.0
    private static let between = 10.0
    /// Kept under the last, for the zoom's buttons to stand in.
    private static let foot = 48.0

    public private(set) var nodes: [Node] = []
    public private(set) var links: [Link] = []
    public private(set) var size = CGSize(width: WorkMap.width, height: WorkMap.top)

    init(_ sections: [MissionControl.Section], tabs: [Core.TabId: Core.Tab], groups: [String: String], now: Date) {
        var top = Self.top
        for section in sections {
            guard let heading = section.rows.first(where: { $0.work?.item == nil }) else { continue }
            let rows = section.rows.filter { $0.work?.item != nil }
            let height = Self.pitch * Double(max(1, rows.count))
            let repository = add(
                heading, .repository, title: heading.title, under: heading.under.first ?? "", tone: .repository,
                center: top + height / 2, rows: [heading.id])
            // A second tab in a worktree may be listed well after the first.
            var branches: [(tree: String?, rows: [MissionControl.Row])] = []
            for row in rows {
                let tree = row.work?.item?.worktree
                if let tree, let place = branches.firstIndex(where: { $0.tree == tree }) {
                    branches[place].rows.append(row)
                } else {
                    branches.append((tree, [row]))
                }
            }
            var line = 0
            for (tree, its) in branches {
                guard let work = its[0].work?.item else { continue }
                let centers = its.indices.map { top + Self.pitch * (Double(line + $0) + 0.5) }
                line += its.count
                var branch = repository
                // A tab in no repository has no branch to stand between.
                if tree != nil {
                    branch = add(
                        its[0], .branch, title: work.branch, under: Self.says(of: work, now), tone: .plain,
                        center: Self.middle(of: centers), rows: its.map(\.id), from: branch)
                }
                // Tabs in one checkout may each be on a PR of their own.
                var at = 0
                for (pr, its) in Self.byPr(its) {
                    let centers = centers[at..<at + its.count]
                    at += its.count
                    var last = branch
                    if let pr {
                        last = add(
                            its[0], .pr, title: "PR \(pr.number)", under: pr.words, tone: Tone(of: pr.state),
                            center: Self.middle(of: Array(centers)), rows: its.map(\.id), from: last)
                    }
                    for (row, center) in zip(its, centers) {
                        guard let tab = row.work?.tab.flatMap({ tabs[$0] }) else { continue }
                        add(
                            row, .tab, title: "\(tab.number) \(tab.name)", under: groups[tab.group] ?? "Idle",
                            tone: Tone(ofGroup: tab.group), center: center, rows: [row.id], from: last)
                    }
                }
            }
            top += height + Self.between
        }
        size.height = nodes.isEmpty ? Self.top : top + Self.foot
    }

    private static func middle(of centers: [Double]) -> Double { centers.reduce(0, +) / Double(centers.count) }

    /// A worktree's rows by the PR each is on, in the order each comes first.
    private static func byPr(_ rows: [MissionControl.Row]) -> [(pr: Core.WorkPr?, rows: [MissionControl.Row])] {
        var found: [(pr: Core.WorkPr?, rows: [MissionControl.Row])] = []
        for row in rows {
            let pr = row.work?.item?.pr
            if let place = found.firstIndex(where: { $0.pr?.number == pr?.number }) {
                found[place].rows.append(row)
            } else {
                found.append((pr, [row]))
            }
        }
        return found
    }

    @discardableResult private mutating func add(
        _ row: MissionControl.Row, _ column: Column, title: String, under: String, tone: Tone, center: Double,
        rows: [String], from parent: Node? = nil
    ) -> Node {
        let frame = CGRect(
            x: column.left, y: center - column.height / 2, width: column.width, height: column.height)
        let node = Node(
            id: "\(column) \(row.id)", row: row.id, column: column, title: title, under: under, tone: tone,
            frame: frame, rows: rows)
        nodes.append(node)
        if let parent {
            links.append(
                Link(
                    from: parent.id, to: node.id, start: CGPoint(x: parent.frame.maxX, y: parent.frame.midY),
                    end: CGPoint(x: frame.minX, y: center)))
        }
        return node
    }

    /// The line under a branch: what waits to be pushed, then its ticket.
    private static func says(of work: Core.MapWork, _ now: Date) -> String {
        if let push = work.counts?.toPush, push > 0 { return "\(counted(push, "commit")) to push" }
        if let ticket = work.ticket { return ticket }
        if let counts = work.counts {
            if let ahead = counts.ahead, ahead > 0 { return "\(counted(ahead, "commit")) ahead" }
            if counts.toPush == 0 { return "Nothing to push" }
        }
        return work.usedAt.map { "Used \(WorkPage.ago($0, now))" } ?? work.place
    }

    static func counted(_ count: Int, _ what: String) -> String { "\(count) \(what)\(count == 1 ? "" : "s")" }

    /// The row's node in this column, or in the nearest it has one in.
    func node(of row: String, in column: Column) -> Node? {
        let its = nodes.filter { $0.rows.contains(row) }
        return its.first { $0.column == column }
            ?? [Column.tab, .pr, .branch, .repository].lazy.compactMap { at in its.first { $0.column == at } }.first
    }

    func children(of node: Node) -> [Node] {
        let to = Set(links.filter { $0.from == node.id }.map(\.to))
        return nodes.filter { to.contains($0.id) }
    }

    func parent(of node: Node) -> Node? {
        let from = links.first { $0.to == node.id }?.from
        return nodes.first { $0.id == from }
    }
}

extension WorkMap.Tone {
    init(of state: Core.ItemState) {
        self =
            switch state {
            case .needsYou, .failed: .failed
            case .working: .needsYou
            case .landing: .landing
            case .passed: .passed
            case .idle: .plain
            }
    }

    init(ofGroup group: String) {
        self =
            switch group {
            case Core.Parts.needs: .needsYou
            case "working": .working
            case "landing", "queue": .landing
            case "failing": .failed
            default: .plain
            }
    }
}

/// How far a map is zoomed, and what of it its window shows.
public struct MapCamera: Equatable {
    static let least = 0.25
    static let most = 2.0
    /// Kept clear around what is brought into view.
    private static let margin = 24.0

    public private(set) var zoom = 1.0
    /// Where the window's corner is on the map as it is zoomed.
    public private(set) var offset = CGPoint.zero
    public private(set) var window = CGSize.zero
    private var content = CGSize.zero

    public var percent: Int { Int((zoom * 100).rounded()) }

    /// What the window shows, in the map's own points.
    public var shown: CGRect {
        CGRect(x: offset.x / zoom, y: offset.y / zoom, width: window.width / zoom, height: window.height / zoom)
    }

    mutating func holds(_ content: CGSize) {
        self.content = content
        keepWithin()
    }

    mutating func sized(_ window: CGSize) {
        self.window = window
        keepWithin()
    }

    mutating func pan(_ by: CGSize) {
        offset.x -= by.width
        offset.y -= by.height
        keepWithin()
    }

    /// Zooms with what is at this point of the window staying there.
    mutating func zoom(to wanted: Double, at point: CGPoint) {
        let now = min(max(wanted, Self.least), Self.most)
        let by = now / zoom
        offset = CGPoint(x: (offset.x + point.x) * by - point.x, y: (offset.y + point.y) * by - point.y)
        zoom = now
        keepWithin()
    }

    mutating func zoom(_ step: SiteZooms.Step) {
        zoom(
            to: Double(SiteZooms.zoom(percent, step)) / 100,
            at: CGPoint(x: window.width / 2, y: window.height / 2))
    }

    /// The whole map in the window, never larger than it is.
    mutating func fit() {
        guard content.width > 0, content.height > 0, window.width > 0, window.height > 0 else { return }
        zoom = min(max(min(window.width / content.width, window.height / content.height, 1), Self.least), Self.most)
        offset = .zero
        keepWithin()
    }

    /// Moves no further than it takes to have all of this in the window.
    mutating func show(_ frame: CGRect) {
        guard window.width > 0, window.height > 0 else { return }
        func moved(_ at: Double, _ size: Double, _ from: Double, _ to: Double) -> Double {
            // The start of one with no room for it all.
            let latest = from * zoom - Self.margin
            return min(max(at, to * zoom + Self.margin - size), latest)
        }
        offset.x = moved(offset.x, window.width, frame.minX, frame.maxX)
        // The columns' titles are over the top of it.
        offset.y = moved(offset.y, window.height, frame.minY - 14, frame.maxY)
        keepWithin()
    }

    private mutating func keepWithin() {
        offset.x = min(max(offset.x, 0), max(0, content.width * zoom - window.width))
        offset.y = min(max(offset.y, 0), max(0, content.height * zoom - window.height))
    }
}

extension MissionControl {
    public static let workMap: Core.ViewId = "work-map"

    /// A row of the Work map: a repository, or a piece of its work.
    public struct WorkRow: Equatable {
        public let repository: Core.WorkRepository
        /// None for the repository itself.
        public let item: Core.MapWork?
        let tab: Core.TabId?
    }

    /// The chosen node of the Work map, as it is read beside it.
    public struct WorkFacts: Equatable {
        public struct Line: Equatable {
            public let name: String
            public let words: String
        }

        public struct Part: Equatable {
            public let title: String
            public let lines: [Line]
            /// Said in place of the lines.
            public let without: String
        }

        public let title: String
        public let about: String
        public let state: String?
        public let tone: WorkMap.Tone
        public let prompt: String
        public let parts: [Part]
        /// What is done with it first.
        public let offers: [Core.Offer]
        /// A repository's merged worktrees to show or hide.
        public let merged: String?
        public let repository: String
        public let foot: String?
    }

    /// Whether the Work map is in front by itself, drawn as a map; among
    /// several views it is a list.
    public var showsMap: Bool { isAlone && front == Self.workMap && parts.views[front] != nil }

    /// The view in front as its bar names it.
    public var barTitle: String { front == Self.workMap ? "Work Map" : title(of: front) }

    /// Each repository's row and its worktrees', the merged ones left out
    /// unless they are asked for or a filter finds them.
    func workSections(matching terms: [String]) -> [Section] {
        guard case .workMap(let repositories) = parts.views[Self.workMap]?.holds else { return [] }
        let items = (parts.views[Self.workMap]?.groups ?? []).flatMap(\.items)
        let all = Dictionary(grouping: items) { $0.mapped?.repository ?? "" }
        return repositories.compactMap { repository in
            let its = (all[repository.key] ?? []).map { row(of: $0, in: repository) }
            let isNamed = !terms.isEmpty && terms.allSatisfy { repository.name.lowercased().contains($0) }
            let found = its.filter { row in
                let isHidden = row.work?.item?.merged == true && !showsMergedOf.contains(repository.key)
                if terms.isEmpty { return !isHidden }
                return isNamed || terms.allSatisfy { row.words.contains($0) }
            }
            if found.isEmpty, !terms.isEmpty, !isNamed { return nil }
            let heading = [self.row(of: repository, with: its)]
            return Section(title: repository.name, state: .idle, rows: (isAlone ? heading : []) + found)
        }
        .filter { !$0.rows.isEmpty }
    }

    private func row(of item: Core.Item, in repository: Core.WorkRepository) -> Row {
        let own = Core.Target.item(view: Self.workMap, item: item.id)
        let work = item.mapped
        let tab = item.tab.flatMap { parts.tabs[$0] }
        let about = [work?.branch, work?.pr.map { "PR \($0.number)" }, work?.ticket].compactMap { $0 }
        let words = [item.title, item.detail, item.searchText, tab.map { "\($0.number) \($0.name)" } ?? ""] + about
        return Row(
            id: item.id, title: tab?.name ?? work?.branch ?? item.title, under: [about.joined(separator: " · ")],
            right: work?.pr?.words ?? "", rightState: work?.pr?.state, state: item.state, number: tab?.number,
            target: own, beside: .whole(.offers(on: own)), words: words.joined(separator: " ").lowercased(),
            work: WorkRow(repository: repository, item: work, tab: item.tab))
    }

    private func row(of repository: Core.WorkRepository, with rows: [Row]) -> Row {
        let id = "repo:\(repository.key)"
        let open = rows.filter { $0.work?.item?.merged != true }
        let trees = Set(open.compactMap { $0.work?.item?.worktree }).count
        let isOne = repository.place != nil
        let under = isOne ? WorkMap.counted(trees, "worktree") : WorkMap.counted(open.count, "tab")
        return Row(
            id: id, title: repository.name, under: [under], right: "", rightState: nil, state: .idle, number: nil,
            target: .nothing, beside: .whole(.offers(on: .item(view: Self.workMap, item: id))), words: "",
            work: WorkRow(repository: repository, item: nil, tab: nil))
    }

    /// The map of the view in front.
    public func map(of listing: Listing) -> WorkMap {
        let groups = Dictionary(parts.groups.map { ($0.key, $0.name) }) { first, _ in first }
        return WorkMap(listing.sections, tabs: parts.tabs, groups: groups, now: now)
    }

    /// The node of a map that is chosen.
    public func node(chosenIn listing: Listing, of map: WorkMap) -> WorkMap.Node? {
        listing.chosen.flatMap { map.node(of: $0.id, in: mapColumn) }
    }

    public var chosenNode: WorkMap.Node? { chosenOnMap?.node }

    private var chosenOnMap: (map: WorkMap, node: WorkMap.Node)? {
        guard showsMap else { return nil }
        let listing = listing(of: front)
        let map = map(of: listing)
        return node(chosenIn: listing, of: map).map { (map, $0) }
    }

    private mutating func choose(_ node: WorkMap.Node) {
        // Which of a branch's tabs was chosen stays so.
        let now = chosen(in: front)?.id
        mapColumn = node.column
        if now.map(node.rows.contains) != true { choose(node.row, in: front) }
    }

    /// Down or up the chosen node's column.
    mutating func stepNode(_ by: Int) {
        guard let (map, node) = chosenOnMap else { return }
        let column = map.nodes.filter { $0.column == node.column }
        guard let at = column.firstIndex(of: node) else { return }
        choose(column[min(max(at + by, 0), column.count - 1)])
    }

    /// Along a link: to what it comes from, or to the nearest it leads to.
    mutating func crossNode(_ way: Int) {
        guard let (map, node) = chosenOnMap else { return }
        if way < 0 { return map.parent(of: node).map { choose($0) } ?? () }
        let chosen = chosen(in: front)?.id
        let away = { (to: WorkMap.Node) in abs(to.frame.midY - node.frame.midY) }
        let children = map.children(of: node)
        let its = children.first { to in to.column != .branch && chosen.map(to.rows.contains) == true }
        if let next = its ?? children.min(by: { away($0) < away($1) }) { choose(next) }
    }

    /// The first or the last of the chosen node's column.
    mutating func endNode(_ way: Int) {
        guard let (map, node) = chosenOnMap else { return }
        let column = map.nodes.filter { $0.column == node.column }
        if let end = way > 0 ? column.last : column.first { choose(end) }
    }

    /// A node pressed with the mouse.
    public mutating func press(node id: String) {
        guard let node = map(of: listing(of: front)).nodes.first(where: { $0.id == id }) else { return }
        give(keysTo: .list)
        choose(node)
        showChosenNode()
    }

    // MARK: What of it is shown

    /// Tells the camera how large the map now is.
    mutating func measureMap() {
        if showsMap { camera.holds(map(of: listing(of: front)).size) }
    }

    /// Whether the chosen node is in the window whole, so not one you panned
    /// away from, which is left where it is.
    var isChosenNodeShown: Bool { chosenNode.map { camera.shown.contains($0.frame) } ?? false }

    mutating func showChosenNode() {
        measureMap()
        if let node = chosenNode { camera.show(node.frame) }
    }

    public mutating func mapWindow(is size: CGSize) {
        let isToBeShown = camera.window == .zero || isChosenNodeShown
        measureMap()
        camera.sized(size)
        if isToBeShown { showChosenNode() }
    }

    public mutating func zoomMap(_ step: SiteZooms.Step) {
        measureMap()
        let isToBeShown = isChosenNodeShown
        camera.zoom(step)
        if isToBeShown { showChosenNode() }
    }

    public mutating func pinchMap(_ by: Double, at point: CGPoint) {
        measureMap()
        camera.zoom(to: camera.zoom * by, at: point)
    }

    public mutating func panMap(_ by: CGSize) {
        measureMap()
        camera.pan(by)
    }

    public mutating func fitMap() {
        measureMap()
        camera.fit()
    }

    // MARK: Merged worktrees

    private func merged(of key: String) -> Int {
        let items = (parts.views[Self.workMap]?.groups ?? []).flatMap(\.items)
        return items.filter { $0.mapped?.repository == key && $0.mapped?.merged == true }.count
    }

    public mutating func toggleMerged(of repository: String) {
        let was = chosen(in: Self.workMap)?.id
        if showsMergedOf.remove(repository) == nil { showsMergedOf.insert(repository) }
        // A merged one that was chosen is no longer on the map.
        if chosen(in: Self.workMap)?.id != was { place("repo:\(repository)", in: Self.workMap) }
        showChosenNode()
    }

    /// What shows or hides a repository's merged worktrees, when it has any.
    public func mergedWords(of repository: Core.WorkRepository) -> String? {
        let count = merged(of: repository.key)
        if count == 0 { return nil }
        let does = showsMergedOf.contains(repository.key) ? "Hide" : "Show"
        return "\(does) its \(WorkMap.counted(count, "merged worktree"))"
    }

    // MARK: Beside it

    public func facts(of row: Row) -> WorkFacts? {
        guard let its = row.work else { return nil }
        let repository = its.repository
        guard let work = its.item else { return facts(of: repository, row) }
        typealias Line = WorkFacts.Line
        let tab = its.tab.flatMap { parts.tabs[$0] }
        let count = { (count: Int?, none: String) in
            count.map { $0 == 0 ? none : WorkMap.counted($0, "commit") } ?? "Not known"
        }
        var branch = [Line(name: "Name", words: work.branch)]
        if let counts = work.counts {
            // With none to compare with, it may have been pushed all the same.
            let hasNoUpstream = counts.toPush == nil && counts.ahead != nil
            branch += [
                Line(name: "Ahead", words: count(counts.ahead, "Nothing")),
                Line(name: "To push", words: hasNoUpstream ? "No upstream" : count(counts.toPush, "Nothing")),
            ]
        }
        if let used = work.usedAt { branch.append(Line(name: "Used", words: WorkPage.ago(used, now))) }
        branch.append(Line(name: "Folder", words: work.place))
        let pr = work.pr.map { [Line(name: "PR \($0.number)", words: $0.words)] }
        let ticket = work.ticket.map { [Line(name: $0, words: "")] }
        let group = tab.flatMap { tab in parts.groups.first { $0.key == tab.group }?.name }
        let since = tab?.since.map { Core.when($0, now: now, in: calendar) }
        let listed = listing(of: Self.workMap).sections.flatMap(\.rows).compactMap { $0.work?.item }
        let hidden = merged(of: repository.key) - listed.filter { $0.merged && $0.repository == repository.key }.count
        return WorkFacts(
            title: tab?.name ?? work.branch,
            about: [tab.map { "Tab \($0.number)" }, repository.place == nil ? nil : repository.name]
                .compactMap { $0 }.joined(separator: " · "),
            state: group.map { [$0, since].compactMap { $0 }.joined(separator: ", ") } ?? (work.merged ? "Merged" : nil),
            tone: tab.map { WorkMap.Tone(ofGroup: $0.group) } ?? .plain, prompt: work.prompt,
            parts: [
                WorkFacts.Part(title: work.worktree == nil ? "Place" : "Branch", lines: branch, without: ""),
                WorkFacts.Part(title: "Pull Request", lines: pr ?? [], without: "None known"),
                WorkFacts.Part(title: "Ticket", lines: ticket ?? [], without: "None"),
            ],
            offers: offers(of: row), merged: nil, repository: repository.key,
            foot: hidden == 0
                ? nil : "\(WorkMap.counted(hidden, "merged worktree")) of \(repository.name) \(hidden == 1 ? "is" : "are") hidden.")
    }

    private func facts(of repository: Core.WorkRepository, _ row: Row) -> WorkFacts {
        let lines = [("Folder", repository.place), ("Lands", repository.lands?.replacing(#/^lands /#, with: ""))].compactMap { name, words in
            words.map { WorkFacts.Line(name: name, words: $0) }
        }
        return WorkFacts(
            title: repository.name, about: row.under.first ?? "", state: nil, tone: .repository, prompt: "",
            parts: lines.isEmpty ? [] : [WorkFacts.Part(title: "Repository", lines: lines, without: "")], offers: [],
            merged: mergedWords(of: repository), repository: repository.key, foot: nil)
    }

    /// The first two things its menu has.
    private func offers(of row: Row) -> [Core.Offer] {
        let items = (parts.views[Self.workMap]?.groups ?? []).lazy.flatMap(\.items)
        let offers = items.first { $0.id == row.id }?.offers.filter(\.allowed) ?? []
        return Array(offers.prefix(2))
    }
}
