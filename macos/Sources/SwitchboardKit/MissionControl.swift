import Foundation

/// Mission control as the app draws it (boards 249, 250, 254, 255, 256, 258, 260, 263, 265, 266, 268, 269 and 270), from the core
/// protocol's views and tabs: what is listed, what is chosen in each view and
/// what has the keys, and what each key of the guide's table does to them.
/// What a key asks of the rest of the app comes back as an `Effect`.
public struct MissionControl: Equatable {
    /// The view the app makes itself, of the tabs.
    public static let tabs: Core.ViewId = "tabs"
    public static let prs: Core.ViewId = "prs"
    public static let tickets: Core.ViewId = "tickets"
    public static let settings: Core.ViewId = "settings"
    public static let autopilot: Core.ViewId = "autopilot"
    public static let reopen: Core.ViewId = "reopen"
    public static let landing: Core.ViewId = "landing"
    public static let reminders: Core.ViewId = "reminders"
    public static let calendar: Core.ViewId = "calendar"
    /// Those whose list takes the room its pane beside leaves.
    private static let tables: Set<Core.ViewId> = [autopilot, routines, tickets, calendar, usage, resources, keys, prs, workMap]
    /// The views whose chosen PR or ticket is read beside them; the CI view
    /// and the Inbox have rows of their own.
    private static let readBeside: Set<Core.ViewId> = [prs, tickets, landing]

    /// The lists that start wider than the others, in points.
    private static let lists: [Core.ViewId: Double] = [ci: 432, landing: 570, reminders: 560, notifications: 460]
    /// The same of the panes beside a table.
    private static let besides: [Core.ViewId: Double] = [
        calendar: 420, resources: 300, usage: 336, keys: 240, prs: 340, tickets: 404, workMap: 298,
    ]

    /// The views a terminal draws as columns, whose sections `h` and `l` go
    /// between as they do there.
    private static let columned: Set<Core.ViewId> = [tabs, prs, tickets, "autopilot", keys]

    /// What has the keys; Tab goes round them in this order.
    /// The Slack view has two of its own, its sections and its reply box.
    public enum Focus: Int, CaseIterable {
        case views, filter
        /// Settings' categories, beside the options of the one in front.
        case categories
        case sections, list, reply, beside, menu
    }

    public enum Effect: Equatable {
        case close
        /// A key of the workspace's, which the server does.
        case send(Key)
        case itemMenu, viewMenu
        /// The web page beside scrolled by lines, or by half of what it shows.
        case scrollPage(Int)
        case scrollPageHalf(Int)
        /// The list of these keys.
        case keys
        /// Something offered of an item or a view, with no menu opened.
        case take(Core.Offer, on: Core.Target)
        /// An option of the view's own menu, by what it does there, which the
        /// server lists only once asked.
        case takeFromMenu(String, of: Core.ViewId)
        case say(String)
    }

    /// Several views shown at once.
    public struct Several: Codable, Equatable {
        public enum Layout: String, Codable, CaseIterable {
            case grid, oneTwo, side

            public var words: String {
                switch self {
                case .grid: "2 × 2"
                case .oneTwo: "1 + 2"
                case .side: "Side by side"
                }
            }
        }

        public static let most = 4
        public static let usual = Several(views: ["slack", "inbox", "usage", "calendar"], layout: .grid)

        public var views: [Core.ViewId]
        public var layout: Layout

        public init(views: [Core.ViewId], layout: Layout) { (self.views, self.layout) = (views, layout) }

        /// The columns they stand in, each its views from the top.
        public var columns: [[Core.ViewId]] {
            if layout == .side || views.count < 3 { return views.map { [$0] } }
            if layout == .oneTwo { return [[views[0]], Array(views.dropFirst())] }
            let isLeft = { (at: Int) in at % 2 == 0 }
            let numbered = Array(views.enumerated())
            return [
                numbered.filter { isLeft($0.offset) }.map(\.element),
                numbered.filter { !isLeft($0.offset) }.map(\.element),
            ]
        }
    }

    /// What is beside a view's items, of the chosen one.
    public enum Beside: Equatable {
        /// Asked for whole, and read.
        case whole(Core.Wanted)
        /// A web page, by its address.
        case page(String)
        /// Nothing, as these words say.
        case nothing(String)
    }

    public struct Row: Equatable, Identifiable {
        public let id: String
        public let title: String
        public let under: [String]
        /// What stands at its right, and how that reads.
        public let right: String
        public let rightState: Core.ItemState?
        public let state: Core.ItemState
        /// The tab's number.
        public let number: Int?
        /// What its menu acts on.
        public let target: Core.Target
        /// What is beside it.
        public let beside: Beside?
        /// What its card on Autopilot's board says.
        public var card: AutopilotBoard.Card?
        /// What names an item whose id changes as it moves, as autopilot's
        /// does once a tab takes it and once that closes.
        var lasting: String?
        /// The sub-heading it is under.
        public var part: String?
        /// A notification the sidebar no longer shows.
        public var isDimmed = false
        /// Where a ticket stands.
        var stands: Core.TicketStands?
        public var time: Core.Millis?
        /// The routine it is, which is read beside the list.
        var routine: Core.Routine?
        /// The option it is, in Settings.
        public var option: Core.SettingOption?
        let words: String
        /// What it is in the CI view.
        public var ci: CiRow?
        /// What it is in the Inbox.
        public var inbox: InboxRow?
        /// What it is in the Resources view.
        var resource: ResourceRow?

        /// The item it is of, which the server knows it by.
        var item: Core.ItemId { ci?.item ?? resource?.item ?? id }
        /// What it is in the Keys view.
        public var key: KeyRow?
        /// Where it stands on the PRs view's board.
        var board: Core.BoardPr?
        /// What a row of Reopen's brings back.
        public internal(set) var reopens: Core.Reopens?
        /// What is done with it first, by its button.
        public internal(set) var usual: Core.Offer?
        /// What it is in the Work map.
        public var work: WorkRow?
        /// What it is in the Slack view.
        public var slack: Core.SlackRow?
        /// What it is in the Notifications view.
        public var notice: NoticeRow?

        /// Whether it is a heading over the rows after it.
        var isHeading: Bool { notice?.heading != nil }
        /// Drawn but never chosen, as a heading is under a filter: its menu
        /// would act on what the filter hides.
        public var isPassedOver = false

        func has(_ terms: [Substring]) -> Bool { terms.allSatisfy { words.contains($0) } }
    }

    /// The rows under one sub-heading, or under none.
    public struct Part: Equatable {
        public let title: String?
        public let rows: [Row]
    }

    public struct Section: Equatable {
        public let title: String
        public let state: Core.ItemState
        public let rows: [Row]
        /// What it is listed under with others.
        public var heading: String?

        /// The rows the keys stop on.
        var stops: [Row] { rows.filter { !$0.isPassedOver } }

        /// How many it lists, a run with its failed checks being one, and a
        /// tab with its processes.
        public var count: Int {
            rows.filter { $0.ci?.check == nil && $0.resource?.item == nil && !$0.isHeading }.count
        }

        /// Its rows by the sub-headings they stand under.
        public var parts: [Part] {
            let starts = rows.indices.filter { $0 == 0 || rows[$0].part != rows[$0 - 1].part }
            return zip(starts, starts.dropFirst() + [rows.count]).map { start, end in
                Part(title: rows[start].part, rows: Array(rows[start..<end]))
            }
        }
    }

    /// A view's rows under their headings, and which of them is chosen.
    public struct Listing: Equatable {
        public let sections: [Section]
        public let chosen: Row?
    }

    /// A view as the list of views names it.
    public struct Named: Equatable, Identifiable {
        public let id: Core.ViewId
        public let title: String
        public let needsYou: Int
        public let hasFailed: Bool
    }

    public struct Heading: Equatable {
        public let title: String
        public let views: [Named]
    }

    private struct Place: Equatable {
        let id: String
        var lasting: String?
        /// What was beside it, which stays while an update leaves it out.
        var beside: Beside?
        let at: Int
        /// The section it is in, and where in it: a table shows that one.
        let section: String?
        let within: Int

        func holds(_ row: Row) -> Bool { row.id == id || lasting != nil && row.lasting == lasting }
    }

    private struct Awaited: Equatable {
        let view: Core.ViewId
        let item: Core.ItemId
    }

    /// How far the pane beside is scrolled, in lines, and how far it goes.
    public struct Scroll: Equatable {
        public private(set) var top = 0
        public private(set) var last = 0
        private var rows = 1
        /// The line it starts at, kept to until it is scrolled.
        private var start: Int?
        private var isScrolled = false

        mutating func move(by lines: Int) {
            (start, isScrolled) = (nil, true)
            top = min(max(top + lines, 0), last)
        }
        mutating func starts(at line: Int) {
            guard !isScrolled else { return }
            start = line
            top = min(line, last)
        }
        mutating func moveHalf(_ way: Int) { move(by: way * max(1, rows / 2)) }
        mutating func fits(last: Int, rows: Int) {
            (self.last, self.rows) = (last, rows)
            top = min(start ?? top, last)
        }
    }

    public private(set) var parts = Core.Parts()
    public private(set) var front: Core.ViewId = MissionControl.tabs
    public private(set) var several: Several?
    public internal(set) var focus = Focus.list
    /// What is typed to filter the view in front, and whether it is being.
    public private(set) var filter: TypedLine?
    public private(set) var isFiltering = false
    /// What is typed to go to a view by its name.
    public private(set) var naming: TypedLine?
    public private(set) var beside = Scroll()
    /// Whether Usage shows the week, rather than today.
    public private(set) var isUsageOfWeek = false
    /// `C-w` waits for a direction.
    public private(set) var isChoosingPane = false
    /// How many rows, or lines, of the list its window shows.
    public var shownRows = 16
    /// The widest there is room for what is beside a list that takes the rest.
    public var mostBeside = Double.infinity
    /// How wide that is drawn, of the width it was given.
    public var besideWidth: Double { min(widths.beside(front), mostBeside) }
    /// Points: the list of views, and the list beside each pane.
    public private(set) var widths: Widths
    /// What the Resources view's table is sorted by, and its tabs opened to
    /// their processes or closed.
    public var sort = ResourceSort()
    var folds: [Core.ItemId: Bool] = [:]
    /// Which rows Reopen has, every kind's with none.
    public private(set) var reopenKind: ReopenKind?
    public private(set) var showsMerged = false
    /// Reopen's section searched, which what is found is chosen in first.
    private var searched: String?
    private var places: [Core.ViewId: Place] = [:]
    /// The Keys view's rows, made as it or how the keys are pressed changes:
    /// their hundreds of keys take a while to write in the Mac's symbols.
    private(set) var keyRows: [Section] = []
    private var pressedBy: KeyTable?
    /// The item to choose once its view lists it, until another is chosen: a
    /// view's sections can load one after another.
    private var awaited: Awaited?
    private var read: Standing?
    /// The comment of it that is new, two notifications being of one ticket.
    private var readNew: String?

    /// What stands beside the list, whose scrolling starts over with another.
    private enum Standing: Equatable {
        case item(Beside)
        case reminder(Core.Target?)
        /// A row of Usage, by its ID.
        case usage(String)
        case event(String)
    }

    /// The day chosen in Reminders' month, as its year, month and day, so it is
    /// that day still in a time zone gone to; none for today, which goes on with
    /// the clock.
    private var day: DateComponents?
    /// The Mac's, as its time zone changes too.
    var calendar = Calendar.autoupdatingCurrent
    /// The Work map's column that `j` and `k` go down.
    var mapColumn = WorkMap.Column.tab
    /// The repositories whose merged worktrees the Work map shows.
    var showsMergedOf: Set<String> = []
    /// What the Work map's window shows of it.
    public internal(set) var camera = MapCamera()
    /// The time it is, for a test.
    var clock: Date?
    var now: Date { clock ?? .now }

    /// The day the calendar shows, none for today.
    private var calendarDay: String?

    public struct Widths: Codable, Equatable {
        public private(set) var views = 212.0
        private var lists: [Core.ViewId: Double] = [:]

        public init() {}
        public func list(_ view: Core.ViewId) -> Double { lists[view] ?? MissionControl.lists[view] ?? 372 }
        /// The pane beside a list that takes the rest, kept as the lists are.
        public func beside(_ view: Core.ViewId) -> Double { lists[view] ?? MissionControl.besides[view] ?? 362 }

        mutating func resizeViews(to width: Double) { views = min(max(width, 150), 360) }
        mutating func resizeList(of view: Core.ViewId, to width: Double) {
            lists[view] = min(max(width, 240), 720)
        }
    }

    /// The repository the sidebar is filtered to.
    public private(set) var repository: String?

    public init(widths: Widths = Widths()) { self.widths = widths }

    // MARK: What it shows

    /// Each heading and its views, Tabs first under Work.
    public var headings: [Heading] {
        let tabs = Named(id: Self.tabs, title: "Tabs", needsYou: filed.needy.count, hasFailed: false)
        var headings = [Heading(title: "Work", views: [tabs])]
        for view in parts.shown {
            let named = Named(
                id: view.id, title: view.title, needsYou: view.needsYou, hasFailed: view.state == .failed)
            if let at = headings.firstIndex(where: { $0.title == view.heading }) {
                headings[at] = Heading(title: view.heading, views: headings[at].views + [named])
            } else {
                headings.append(Heading(title: view.heading, views: [named]))
            }
        }
        return headings
    }

    /// The tabs in the groups of the Tabs view.
    private var filed: Core.Parts { parts.filed(under: repository) }

    /// Groups the Tabs view as the sidebar filtered to a repository is.
    public mutating func filter(to repository: String?) { self.repository = repository }

    private var listed: [Named] { headings.flatMap(\.views) }

    public func title(of view: Core.ViewId) -> String {
        listed.first { $0.id == view }?.title ?? view.prefix(1).uppercased() + view.dropFirst()
    }

    /// The line under a view's title.
    public func line(of view: Core.ViewId, now: Date = .now, clock: DayClock = DayClock()) -> String {
        if view == Self.calendar, let shown = shownDay { return line(of: shown, now: now, clock: clock) }
        if view == Self.reminders, parts.views[view]?.standing.type == .loaded { return remindersLine }
        if view == Self.usage, let usageLine { return usageLine }
        if view == Self.slack, let shown = parts.views[view] { return slackLine(shown, now: .now) }
        guard view == Self.tabs else {
            guard let shown = parts.views[view] else { return "" }
            let read = shown.readAt.map { "read \(WorkPage.ago($0, now))" }
            return [shown.line, read ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
        }
        let open = "\(parts.tabs.count) open"
        return switch filed.needy.count {
        case 0: open
        case 1: "\(open) · 1 needs you"
        case let n: "\(open) · \(n) need you"
        }
    }

    /// What the Calendar view holds, once it has a calendar to show.
    public var calendarDays: Core.CalendarDays? {
        guard case .calendar(let calendar) = parts.views[Self.calendar]?.holds else { return nil }
        return calendar
    }

    /// The day the Calendar view shows.
    public var shownDay: Core.CalendarDay? { calendarDays.flatMap { $0.day(calendarDay ?? $0.today) } }
    public var isOnToday: Bool { calendarDay == nil }

    /// The chosen event of the day shown.
    public var chosenEvent: Core.Event? {
        let chosen = chosen(in: Self.calendar)?.id
        return shownDay?.events.first { $0.item == chosen }
    }

    private func line(of shown: Core.CalendarDay, now: Date, clock: DayClock) -> String {
        let now = Core.Millis(now.timeIntervalSince1970 * 1000)
        let next = isOnToday ? shown.events.first { ($0.starts ?? 0) > now && $0.you != .notGoing } : nil
        let said = next.flatMap { event in event.starts.map { "next: \(event.title) at \(clock.time($0))" } }
        return [clock.named(shown.date), said].compactMap { $0 }.joined(separator: " · ")
    }

    /// Why another day than the one shown can't be, or nothing once it is.
    public mutating func moveCalendar(by days: Int, clock: DayClock = DayClock()) -> Effect? {
        guard let calendarDays else { return nil }
        guard let to = clock.day(days, after: calendarDay ?? calendarDays.today), calendarDays.day(to) != nil
        else { return .say(calendarDays.beyond) }
        showDay(to == calendarDays.today ? nil : to)
        return nil
    }

    public mutating func showToday() { showDay(nil) }

    /// Its events are chosen from the first.
    private mutating func showDay(_ to: String?) {
        (calendarDay, places[Self.calendar]) = (to, nil)
        settle()
    }

    /// What a view says under its header, over its items.
    public func note(of view: Core.ViewId) -> String? { parts.views[view]?.note }

    /// What a view says in place of its items, or over the ones from before.
    public func says(_ view: Core.ViewId) -> String? {
        if view == Self.tabs { return parts.tabs.isEmpty ? "No tab is open." : nil }
        guard let shown = parts.views[view] else {
            return parts.hasViews ? "Nothing to show now." : "Loading…"
        }
        return switch shown.standing.type {
        case .loading: "Loading…"
        case .loaded: nil
        case .empty, .needsSetup, .failed: shown.standing.words
        }
    }

    public func isBoard(_ view: Core.ViewId) -> Bool {
        [Self.tabs, Self.autopilot].contains(view) && several == nil
    }
    public var isAlone: Bool { several == nil }
    /// Whether a view shows one of its sections at a time, as a table.
    public func isTable(_ view: Core.ViewId) -> Bool { view == Self.reopen && several == nil }
    public func isReadBeside(_ view: Core.ViewId) -> Bool { Self.readBeside.contains(view) }

    /// A view's listing as the Tickets' board, none for another view, for one
    /// of several and with no ticket to show.
    public func ticketsBoard(of view: Core.ViewId, _ listing: Listing, now: Date = .now) -> TicketsBoard? {
        guard view == Self.tickets, isAlone, !listing.sections.isEmpty else { return nil }
        return TicketsBoard(listing.sections, parts, now: now)
    }

    /// A view's rows under their headings, those the filter finds in the one
    /// in front.
    public func sections(of view: Core.ViewId) -> [Section] {
        let terms = view == front ? (filter?.text ?? "").lowercased().split(whereSeparator: \.isWhitespace) : []
        if view == Self.workMap { return workSections(matching: terms.map(String.init)) }
        if view == Self.notifications {
            return noticeSections(with: terms)
        }
        return Self.found(terms, in: view == Self.tabs ? tabSections : itemSections(of: view))
    }

    /// Those of a section's rows with every term.
    private static func found(_ terms: [Substring], in all: [Section]) -> [Section] {
        if terms.isEmpty { return all }
        return all.compactMap { section in
            let found = section.rows.filter { $0.has(terms) }
            if found.isEmpty { return nil }
            return Section(title: section.title, state: section.state, rows: found, heading: section.heading)
        }
    }

    private var tabSections: [Section] {
        let filed = filed
        return filed.groups.compactMap { group in
            let rows = filed.tabs(in: group.key).map(row(of:))
            if rows.isEmpty { return nil }
            return Section(title: group.name, state: Core.Parts.state(of: group.key), rows: rows)
        }
    }

    private func row(of tab: Core.Tab) -> Row {
        let pr = tab.pr.flatMap { parts.prs[$0] }
        let asks = parts.asks(tab).map { "Asks: \($0)" }
        let about = [
            tab.repository, tab.pr.map(\.numbered), pr?.status.words, tab.since.map { Core.when($0) },
        ]
        let under = [asks ?? tab.says, about.compactMap { $0 }.joined(separator: " · ")]
        let words = [
            "\(tab.number)", tab.name, tab.pr ?? "", tab.pr?.numbered ?? "", tab.directory ?? "",
        ]
        return Row(
            id: "\(tab.id)", title: tab.name, under: under.filter { !$0.isEmpty }, right: "",
            rightState: nil, state: Core.Parts.state(of: tab.group) == .needsYou ? .needsYou : .idle, number: tab.number,
            target: .tab(tab.id), beside: nil, words: words.joined(separator: " ").lowercased())
    }

    func itemSections(of view: Core.ViewId) -> [Section] {
        if view == Self.usage { return usageSections() }
        if view == Self.reminders {
            let items = parts.views[view]?.groups.flatMap(\.items) ?? []
            return Self.reminderSections(items, tabs: parts.tabs, now: now, in: calendar)
        }
        if view == Self.calendar, let events = shownDay?.events {
            let clock = DayClock()
            let titled = [("All day", events.filter(\.allDay)), ("", events.filter { !$0.allDay })]
            return titled.filter { !$0.1.isEmpty }.map { title, events in
                Section(title: title, state: .idle, rows: events.map { row(of: $0, clock: clock) })
            }
        }
        return switch view {
        case Self.ci: ciSections()
        case Self.inbox: inboxSections()
        case Self.resources: resourceSections(keeping: places[view]?.id)
        case Self.keys: keyRows
        case Self.reopen: reopenSections
        // Among several views its rows are a list's, which says all in words.
        case Self.slack where isAlone: slackSections()
        default: grouped(view)
        }
    }

    /// Whether Reopen lists its merged worktrees, unfolded or searched.
    public var listsMerged: Bool {
        let isSearched = front == Self.reopen && filter?.text.contains { !$0.isWhitespace } == true
        return showsMerged || isSearched
    }

    /// Reopen's rows of the kinds shown, the merged worktrees with them once
    /// they are, or while a filter may find one.
    private var reopenSections: [Section] {
        let hasMerged = listsMerged
        return grouped(Self.reopen).compactMap { section in
            let rows = section.rows.filter { row in
                guard let kind = row.reopens?.kind else { return true }
                let isFolded = kind == .mergedWorktree && !hasMerged
                return !isFolded && reopenKind?.has(kind) != false
            }
            return rows.isEmpty ? nil : Section(title: section.title, state: section.state, rows: rows)
        }
    }

    /// Every section Reopen has, those a filter finds nothing in too, and how
    /// many it finds in each.
    public func shelves(of listing: Listing) -> [Shelf] {
        reopenSections.map { section in
            let found = listing.sections.first { $0.title == section.title }?.rows ?? []
            return Shelf(
                title: section.title, count: found.filter { $0.reopens?.kind != .mergedWorktrees }.count,
                rows: found, isChosen: found.contains { $0.id == listing.chosen?.id })
        }
    }

    /// What the filter of the view in front is for.
    public var filterWords: String {
        guard isTable(front) else {
            return switch front {
            case Self.settings: "Search every category"
            case Self.keys: "Filter keys, words, tags"
            default: "Filter"
            }
        }
        let section = isFiltering ? searched : column(by: 0)?.title
        return section.map { "Search \($0.lowercased())" } ?? "Search"
    }

    /// The closed tab chosen whose last screen is drawn under the table.
    public var lastScreen: Row? {
        guard isTable(front), let row = chosen(in: front), row.reopens?.hasScreen == true else { return nil }
        return row
    }

    private func row(of event: Core.Event, clock: DayClock) -> Row {
        return Row(
            id: event.item, title: event.title, under: [event.times(clock)], right: "", rightState: nil,
            state: event.you == .notAnswered ? .needsYou : .idle, number: nil,
            target: .item(view: Self.calendar, item: event.item), beside: nil, time: event.starts,
            words: "\(event.title) \(event.detail)".lowercased())
    }

    private func grouped(_ view: Core.ViewId) -> [Section] {
        (parts.views[view]?.groups ?? []).filter { !$0.items.isEmpty }.map { group in
            Section(
                title: group.title, state: group.items[0].board?.column.state ?? group.items[0].state,
                rows: group.items.map { item in
                    item.work.map { row(of: item, $0, in: group.title) } ?? row(of: item, in: view)
                }, heading: group.heading)
        }
    }

    /// What a PR's or a ticket's card says beyond its item's words.
    private func wordsOnCard(_ item: Core.Item) -> [String] {
        if let stands = item.stands { return [stands.assignee, stands.pr?.numbered].compactMap { $0 } }
        guard let board = item.board, let pr = item.pr else { return [] }
        if board.column == .merged {
            return [pr.numbered] + (board.mergedBy.map { [$0.name, $0.you ? "you" : ""] } ?? [])
        }
        let tab = parts.tab(on: pr)
        let group = tab.flatMap { tab in parts.groups.first { $0.key == tab.group } }
        let words = [pr.numbered, board.landing, tab?.key, tab?.name, group?.name].compactMap { $0 }
        return words + board.asked + board.approvedBy
    }

    func row(of item: Core.Item, in view: Core.ViewId) -> Row {
        let pr = view == Self.prs ? item.pr.flatMap { parts.prs[$0] } : nil
        let words = ([item.title, item.detail, item.searchText] + wordsOnCard(item))
            .joined(separator: " ").lowercased()
        let whole = item.pr.map(Core.Wanted.pr) ?? item.ticket.map(Core.Wanted.ticket)
        let own = Core.Target.item(view: view, item: item.id)
        // A routine's item holds all that is read beside it.
        let beside = item.routine != nil ? Core.Wanted.offers(on: own) : isReadBeside(view) ? whole : nil
        // A table has the rest of what a row's line says in columns, and under it.
        let isOfTable = isTable(view) && item.reopens.map { $0.kind != .mergedWorktrees } ?? false
        let prompt = isOfTable ? item.reopens?.prompt ?? "" : nil
        let detail = pr.map { "\($0.id.numbered) · \($0.id.repository)" } ?? prompt ?? item.detail
        return Row(
            id: item.id, title: pr?.title ?? item.title,
            under: [detail].filter { !$0.isEmpty },
            right: pr?.status.words ?? item.option?.value ?? item.time.map { Core.when($0) } ?? "",
            rightState: pr?.status.state, state: item.state, number: nil, target: own, beside: beside.map(Beside.whole),
            part: item.part, stands: item.stands, time: item.time, routine: item.routine, option: item.option, words: words,
            board: item.board, reopens: item.reopens,
            usual: item.offers.first { Self.reopening.contains($0.action) && $0.allowed })
    }

    private static let reopening: Set<String> = ["reopen", "resume-session", "open-tab-here"]

    /// An item of autopilot's: beside it its issue's page, its plan note, or
    /// its ticket as the server has it.
    private func row(of item: Core.Item, _ work: Core.Work, in column: String) -> Row {
        let read = work.plan.map(Core.Wanted.note) ?? item.ticket.map(Core.Wanted.ticket)
        let words = [item.title, item.detail, item.searchText].joined(separator: " ").lowercased()
        return Row(
            id: item.id, title: isAlone ? work.title : item.title, under: item.detail.isEmpty ? [] : [item.detail], right: "",
            rightState: nil, state: item.state, number: nil, target: .item(view: Self.autopilot, item: item.id),
            beside: work.page.map(Beside.page) ?? read.map(Beside.whole) ?? .nothing(work.noPlan ?? "No plan"),
            card: AutopilotBoard.card(of: item, work, in: column, parts),
            lasting: "\(item.ticket ?? "") \(work.title)", words: words)
    }

    /// What drawing a view takes, its rows built once.
    public func listing(of view: Core.ViewId) -> Listing {
        let sections = sections(of: view)
        return Listing(sections: sections, chosen: chosen(of: sections, in: view))
    }

    public func chosen(in view: Core.ViewId) -> Row? { listing(of: view).chosen }

    private func chosen(of sections: [Section], in view: Core.ViewId) -> Row? {
        let rows = sections.flatMap(\.stops)
        if view == Self.reminders, showsMonth {
            let onDay = rows.filter { isOnChosenDay($0) }
            return onDay.first { $0.id == places[view]?.id } ?? onDay.first
        }
        guard let place = places[view] else {
            // A repository leads its worktrees on the map, none of them itself.
            if view == Self.workMap { return rows.first { $0.work?.item != nil } ?? rows.first }
            // A split source lists its parts first, which may hold older ones.
            if view == Self.slack, isAlone { return Self.opened(rows) }
            guard view == Self.notifications else { return rows.first }
            // A heading only while every source is folded.
            return Self.newest(of: rows.filter { !$0.isHeading }) ?? rows.first
        }
        let run = { (row: Row) in row.ci != nil && place.id.hasPrefix(row.id + Self.checkMark) }
        let tab = { (row: Row) in row.resource != nil && place.id.hasPrefix(row.id + Self.processMark) }
        let itself =
            rows.first { $0.id == place.id } ?? rows.first(where: place.holds) ?? rows.first(where: run) ?? rows.first(where: tab)
            ?? (view == Self.notifications ? heading(over: place.id, among: rows) : nil)
        if let row = itself { return row }
        if place.lasting != nil { return nil }
        // One that has gone leaves its place to what came there, a check that
        // fails no longer to its run, and a process that has ended to its tab.
        let section = isTable(view) ? sections.first { $0.title == place.section } : nil
        if let left = section?.rows, !left.isEmpty { return left[min(place.within, left.count - 1)] }
        return rows.isEmpty ? nil : rows[min(place.at, rows.count - 1)]
    }

    /// What is beside the view in front.
    public var isBeside: Beside? { isBeside(listing(of: front)) }

    /// The same, of the listing of the view in front.
    public func isBeside(_ listing: Listing) -> Beside? { isAlone ? listing.chosen?.beside ?? kept : nil }

    /// What stays beside Autopilot's board while the chosen item is in none of
    /// its columns, until the person moves on or leaves the view, or
    /// autopilot, its view or, for a page, the browser view is turned off.
    private var kept: Beside? {
        // None at all have come yet from a server just started.
        if parts.hasViews, parts.views[front] == nil { return nil }
        if case .autopilot(nil) = parts.views[front]?.holds { return nil }
        guard isMissing, let beside = places[front]?.beside else { return nil }
        if case .page = beside, parts.settings["browser_view"] == .on(false) { return nil }
        return beside
    }

    /// Goes on to what is in a missing item's place, as the view is come to.
    private mutating func leavesMissing() {
        if parts.hasViews, isMissing, !takesPlace() { places[front] = nil }
    }

    /// Whether the item chosen on Autopilot's board is in none of its columns.
    public var isMissing: Bool { places[front]?.lasting != nil && chosen(in: front) == nil }

    /// What is read beside the view in front.
    public var reading: Core.Wanted? { if case .whole(let target) = isBeside { target } else { nil } }

    /// The address of the web page beside it.
    public var page: String? { if case .page(let address) = isBeside { address } else { nil } }

    /// Whether Reminders is in front by itself, whose keys go by the days of
    /// the month beside its list.
    public var showsMonth: Bool { isAlone && front == Self.reminders && parts.views[front] != nil }

    var chosenDay: Date { calendar.startOfDay(for: day.flatMap(gregorian.date(from:)) ?? now) }

    /// What a chosen day is kept and told to the server by, whatever calendar
    /// the Mac goes by.
    private var gregorian: Calendar {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = calendar.timeZone
        return gregorian
    }

    private func isOnChosenDay(_ row: Row) -> Bool {
        calendar.isDate(Core.date(row.time ?? 0), inSameDayAs: chosenDay)
    }

    /// Which of them stands beside the list, none with no pane there.
    private var standing: Standing? {
        if showsMonth { return .reminder(chosen(in: front)?.target) }
        if hasDetails { return chosen(in: front).map { .usage($0.id) } }
        let isDay = isAlone && front == Self.calendar && calendarDays != nil
        return isDay ? chosen(in: front).map { .event($0.id) } : isBeside.map(Standing.item)
    }
    private var hasBeside: Bool { standing != nil }

    /// The chosen notification of the Inbox.
    public var notification: InboxRow? { chosen(in: front)?.inbox }

    /// The view that what is typed goes to.
    public var named: Core.ViewId? {
        guard let typed = naming?.text.lowercased(), !typed.isEmpty else { return nil }
        let starts = listed.first { $0.title.lowercased().hasPrefix(typed) }
        return (starts ?? listed.first { $0.title.lowercased().contains(typed) })?.id
    }

    /// What the server is told the app has in front.
    public var viewing: Viewing {
        let typed = filter?.text ?? ""
        let row = chosen(in: front)
        return Viewing(
            view: front, item: row?.item, filter: typed.isEmpty ? nil : typed,
            others: several?.views.filter { $0 != front } ?? [],
            day: showsMonth ? day.map(dayId) : front == Self.calendar ? calendarDay : nil)
    }

    /// A day as the server is told it.
    private func dayId(_ day: DateComponents) -> String {
        String(format: "%04d-%02d-%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
    }

    // MARK: What changes it

    public mutating func hold(_ now: Core.Parts) {
        // What is chosen stays so while others come and go around it.
        // Among several views a reminder nobody chose is only the first listed.
        let hasReminder = showsMonth || shownViews.contains(Self.reminders) && places[Self.reminders] != nil
        for view in Set(shownViews) where view != Self.reminders || hasReminder {
            chosen(in: view).map { place($0.id, in: view) }
        }
        // One asked for before the view had come is chosen as it does.
        let isNodeShown = isChosenNodeShown
        let hadView = parts.views[Self.reminders] != nil
        let chosenThere = hasReminder ? chosen(in: Self.reminders).flatMap { isOnChosenDay($0) ? $0.id : nil } : nil
        let reminder = hadView ? chosenThere : places[Self.reminders]?.id
        let hasNewKeys = now.views[Self.keys] != parts.views[Self.keys]
        let left = isTable(front) ? places[front]?.id : nil
        let slack = showsSlack ? slackPlace : nil
        parts = now
        openHeavyTabs()
        makeKeys(isNew: hasNewKeys)
        // A reminder on the chosen day set to another takes the day with it.
        if let reminder, let row = row(reminder, in: Self.reminders) {
            place(row.id, in: Self.reminders)
            if let time = row.time { go(to: Core.date(time)) }
        }
        // A day no longer read, or that has become today.
        if let calendarDay, let calendarDays, calendarDay == calendarDays.today || calendarDays.day(calendarDay) == nil {
            showDay(nil)
        }
        if let slack { keepSlack(at: slack) }
        if let left, !left.isEmpty, !lists(left, in: front) { awaited = Awaited(view: front, item: left) }
        if let awaited, lists(awaited.item, in: awaited.view) { choose(awaited.item, in: awaited.view) }
        settle()
        if isNodeShown { showChosenNode() } else { measureMap() }
    }

    /// The keys are pressed another way (`KeyTable.current`).
    public mutating func keysChanged() { makeKeys(isNew: false) }

    private mutating func makeKeys(isNew: Bool) {
        guard isNew || pressedBy != KeyTable.current else { return }
        pressedBy = KeyTable.current
        keyRows = Self.keySections(of: parts.views[Self.keys], pressedBy)
    }

    private func lists(_ item: Core.ItemId, in view: Core.ViewId) -> Bool {
        // A folded source has its own still, its heading standing for them.
        if view == Self.notifications {
            let groups = parts.views[view]?.groups ?? []
            return groups.contains { $0.item == item || $0.items.contains { $0.id == item } }
        }
        return sections(of: view).contains { $0.rows.contains { $0.id == item } }
    }

    private var shownViews: [Core.ViewId] { several?.views ?? [front] }

    /// Opens on a view, on one of its items.
    public mutating func open(_ wanted: Viewing) {
        makeKeys(isNew: false)
        // One with nothing in it is sent only once it is in front.
        show(wanted.view)
        if calendarDay != nil { showDay(nil) }
        (filter, isFiltering) = (nil, false)
        if let typed = wanted.filter, !typed.isEmpty { filter = TypedLine(typed) }
        // Whichever of several is in front.
        places[Self.notifications] = nil
        // Today, as each opening of a terminal's mission control has it.
        (day, places[Self.reminders]) = (nil, nil)
        if isUsageOfWeek { showUsage(ofWeek: false) }
        // The server knows a run or a tab, not the check or the process of it
        // that was chosen, and the item it was left on may have another id
        // since.
        let chosen = chosen(in: front)?.item
        let item = wanted.item.flatMap { $0 == chosen ? nil : $0 }
        // One gone since, a session resumed say, leaves its place as it was; one
        // not loaded yet is chosen as it comes.
        awaited = item.map { Awaited(view: front, item: $0) }
        if let item, lists(item, in: front) { choose(item, in: front) }
        // Opened by name, or on a message since gone.
        if showsSlack, !(wanted.item.map { lists($0, in: front) } ?? false) {
            awaited = nil
            goToSection(0)
        }
        leavesMissing()
        settle()
        showChosenNode()
    }

    /// Goes to a view with its filter typed, mission control staying as it is.
    public mutating func show(_ view: Core.ViewId, filteredBy typed: String) {
        show(view)
        (filter, isFiltering) = (TypedLine(typed), false)
        settle()
    }

    /// Brings a view to the front, alone unless it is one of several shown.
    public mutating func show(_ view: Core.ViewId) {
        let didShowMap = showsMap
        startsAfresh([view])
        let isOpened = !shownViews.contains(view)
        if several?.views.contains(view) == false { several = nil }
        let isOther = view != front
        if isOther { (filter, isFiltering) = (nil, false) }
        (front, naming) = (view, nil)
        if isOther { leavesMissing() }
        if focus != .views { focus = .list }
        // Slack opens a conversation at its newest.
        if isOpened, showsSlack { goToSection(0) }
        settle()
        if !didShowMap { showChosenNode() }
    }

    /// Notifications starts on its newest each time it comes to be shown, where
    /// the other views stay on what was chosen in them.
    private mutating func startsAfresh(_ views: [Core.ViewId]) {
        let isNew = views.contains(Self.notifications) && !shownViews.contains(Self.notifications)
        if isNew { places[Self.notifications] = nil }
    }

    public mutating func showSeveral(_ now: Several) {
        guard let first = now.views.first else { return }
        if now.views.count == 1 {
            several = nil
            return show(first)
        }
        startsAfresh(now.views)
        (several, front, filter, isFiltering, focus) = (now, first, nil, false, .list)
        settle()
    }

    mutating func place(_ row: String, in view: Core.ViewId) {
        places[view] = place(of: row, in: view)
    }

    public mutating func choose(_ row: String, in view: Core.ViewId) {
        awaited = nil
        place(row, in: view)
        if view == Self.reminders, let time = self.row(row, in: view)?.time { go(to: Core.date(time)) }
        settle()
    }

    private func row(_ id: String, in view: Core.ViewId) -> Row? {
        sections(of: view).flatMap(\.rows).first { $0.id == id }
    }

    private mutating func go(to date: Date) {
        let isToday = calendar.isDate(date, inSameDayAs: now)
        day = isToday ? nil : gregorian.dateComponents([.year, .month, .day], from: date)
    }

    /// Chooses a day of Reminders' month, and its first reminder.
    public mutating func choose(day: Date) {
        go(to: day)
        (places[Self.reminders], awaited) = (nil, nil)
        (focus, isFiltering) = (.list, false)
        settle()
    }

    public mutating func chooseToday() { choose(day: now) }

    public mutating func moveMonth(_ by: Int) { moveDay(.month, by) }

    /// A month on keeps the day within that month.
    private mutating func moveDay(_ unit: Calendar.Component, _ by: Int) {
        if let to = calendar.date(byAdding: unit, value: by, to: chosenDay) { choose(day: to) }
    }

    /// The section charted stays, though its chosen row has nothing in the
    /// other span.
    public mutating func showUsage(ofWeek isWeek: Bool) {
        let its = chosen(in: Self.usage)?.id
        let was = sections(of: Self.usage).first { $0.rows.contains { $0.id == its } }
        isUsageOfWeek = isWeek
        let rows = sections(of: Self.usage).first { $0.title == was?.title }?.rows ?? []
        if let its, let was, !rows.isEmpty {
            let at = was.rows.firstIndex { $0.id == its } ?? 0
            choose(rows.contains { $0.id == its } ? its : rows[min(at, rows.count - 1)].id, in: Self.usage)
        }
        settle()
    }

    /// A row pressed with the mouse: its view has the keys, and it is chosen.
    public mutating func press(_ row: String, in view: Core.ViewId) {
        if view != front { show(view) }
        (focus, isFiltering, naming) = (.list, false, nil)
        choose(row, in: view)
    }

    public mutating func give(keysTo now: Focus) {
        (focus, isFiltering, naming) = (now, false, nil)
        settle()
    }

    /// One of Reopen's sections pressed: its first row is chosen.
    public mutating func press(section title: String) {
        (focus, isFiltering) = (.list, false)
        guard column(by: 0)?.title != title else { return }
        let section = sections(of: front).first { $0.title == title }
        if let row = section?.rows.first { choose(row.id, in: front) }
    }

    public mutating func showReopen(only kind: ReopenKind?) {
        reopenKind = kind
        (places[Self.reopen], awaited) = (nil, nil)
        settle()
    }

    /// On the row chosen as it was, not one left on that is listed again.
    public mutating func foldMerged() {
        if let row = chosen(in: Self.reopen) { choose(row.id, in: Self.reopen) }
        showsMerged = !listsMerged
    }

    /// Mission control opened again: what Reopen lists is as it first was.
    public mutating func startOver() { (reopenKind, showsMerged) = (nil, false) }

    public mutating func startFilter() {
        searched = column(by: 0)?.title ?? searched
        filter = filter ?? TypedLine()
        (isFiltering, focus, naming) = (true, .list, nil)
    }

    /// Has the pane beside start with this line in view, a few over it.
    public mutating func startBeside(at line: Int) { beside.starts(at: max(0, line - Self.aboveWhy)) }
    public mutating func scrollBeside(by lines: Int) {
        beside.move(by: lines)
    }
    public mutating func besideFits(last: Int, rows: Int) { beside.fits(last: last, rows: rows) }
    public mutating func resizeViews(to width: Double) { widths.resizeViews(to: width) }
    public mutating func resizeList(to width: Double) {
        widths.resizeList(of: front, to: Self.tables.contains(front) ? min(width, mostBeside) : width)
    }

    private func place(of row: String, in view: Core.ViewId) -> Place {
        let sections = sections(of: view)
        let section = sections.first { $0.rows.contains { $0.id == row } }
        let its = section?.rows.first { $0.id == row }
        return Place(
            id: row, lasting: its?.lasting, beside: its?.beside,
            at: sections.flatMap(\.stops).firstIndex { $0.id == row } ?? 0, section: section?.title,
            within: section?.rows.firstIndex { $0.id == row } ?? 0)
    }

    private mutating func settle() {
        let now = standing
        let new = notification?.news.comment
        if now != read || new != readNew { (read, readNew, beside) = (now, new, Scroll()) }
        if !stops.contains(focus) { focus = .list }
    }

    private var stops: [Focus] {
        Focus.allCases.filter {
            switch $0 {
            case .filter: true
            case .beside: hasBeside
            case .categories: showsCategories
            case .sections: showsSlack
            case .reply: slackReply != nil
            case .views, .list, .menu: true
            }
        }
    }

    // MARK: Keys

    /// Does what a key does here; the rest of the app does the `Effect`.
    /// `edges` are the pane resize keys, as `KeyTable` has them.
    public mutating func press(_ pressed: Key, edges: [Key: Int] = [:]) -> Effect? {
        let key = pressed.normalized
        let (node, typed) = (chosenNode, filter?.text)
        defer {
            settle()
            // A filter lays the map out again, its nodes in other places.
            if chosenNode != node || filter?.text != typed { showChosenNode() }
        }
        if naming != nil { return pressNaming(key) }
        if isFiltering, let done = pressFilter(key) { return done.effect }
        if isChoosingPane {
            isChoosingPane = false
            if goToPane(key) { return nil }
        }
        if let columns = edges[key], hasEdge(for: key) {
            resize(columns)
            return nil
        }
        if key.mods.alt { return pressMeta(key) }
        return pressPlain(key)
    }

    /// Whether a line being typed took a key, and what comes of it.
    private struct Taken { var effect: Effect? }

    private mutating func pressNaming(_ key: Key) -> Effect? {
        switch key {
        case Key(.named("Esc")): naming = nil
        case Key(.named("Enter")):
            guard let named else { return nil }
            show(named)
            focus = .list
        case let key:
            if naming?.take(key) != true, key.mods.alt {
                naming = nil
                return pressMeta(key)
            }
        }
        return nil
    }

    private mutating func pressFilter(_ key: Key) -> Taken? {
        switch key {
        case Key(.named("Esc")):
            isFiltering = false
            clearFilter()
        case Key(.named("Enter")):
            isFiltering = false
            if filter?.text.isEmpty == true { clearFilter() }
        case Key(.named("Down")), Key(.char("n"), Mods(ctrl: true)): stepRow(1, crossesGroups: true)
        case Key(.named("Up")), Key(.char("p"), Mods(ctrl: true)): stepRow(-1, crossesGroups: true)
        case let key:
            let before = filter?.text
            guard filter?.take(key) == true else {
                isFiltering = false
                return nil
            }
            // What is found is chosen from its top.
            if filter?.text != before {
                (places[front], awaited) = (nil, nil)
                if isTable(front) {
                    places[front] = Place(id: "", at: 0, section: searched, within: 0)
                    if let row = chosen(in: front) { choose(row.id, in: front) }
                }
                if showsMonth, let found = sections(of: front).first?.rows.first { choose(found.id, in: front) }
            }
        }
        return Taken()
    }

    /// The Notifications go back to their newest, as in a terminal.
    private mutating func clearFilter() {
        filter = nil
        if front == Self.notifications { places[front] = nil }
    }

    /// The keys with `M-`: mission control's own, and else the workspace's.
    private mutating func pressMeta(_ key: Key) -> Effect? {
        switch key {
        case Key(.char(" "), Mods(alt: true)), Key(.char("w"), Mods(alt: true)): return .close
        case Key(.named("Esc"), Mods(alt: true)) where focus == .beside: give(keysTo: .list)
        case Key(.char("]"), Mods(alt: true)): goToHeading(1)
        case Key(.char("["), Mods(alt: true)): goToHeading(-1)
        default: return .send(key)
        }
        return nil
    }

    private mutating func pressPlain(_ key: Key) -> Effect? {
        if key.mods == Mods(ctrl: true) {
            switch key.code {
            case .char("n"): moveRow(1)
            case .char("p"): moveRow(-1)
            case .char("d"): return half(1)
            case .char("u"): return half(-1)
            case .char("w"): isChoosingPane = true
            case .char("c"): return .close
            default: break
            }
            return nil
        }
        if front == Self.routines, focus != .views, let effect = routineEffect(of: key) { return effect }
        switch key.code {
        case .char("j"), .named("Down"): move(1)
        case .char("k"), .named("Up"): move(-1)
        case .char("h"), .named("Left"): return sideways(-1)
        case .char("l"), .named("Right"): return sideways(1)
        case .char("g"): end(-1)
        case .char("G"): end(1)
        case .char("H") where showsMonth: moveMonth(-1)
        case .char("L") where showsMonth: moveMonth(1)
        case .char("J"): return scrollBeside(1)
        case .char("K"): return scrollBeside(-1)
        case .char("]"): goToView(1)
        case .char("["): goToView(-1)
        case .char("v"): naming = TypedLine()
        case .char("/"): startFilter()
        case .char("m"): return .viewMenu
        case .char("?"): return .keys
        case .char("q"): return .close
        case .char(let digit) where ("1"..."9").contains(digit) && front == Self.tabs:
            let number = Int(String(Character(digit)))
            let row = sections(of: front).flatMap(\.rows).first { $0.number == number }
            if let row { choose(row.id, in: front) }
        case .named("Tab"): tab(1)
        case .named("BackTab"): tab(-1)
        case .named("Enter"), .char(" "): return enter()
        case .function(10) where key.mods.shift:
            return effectOfChosen ?? .viewMenu
        case .named("Esc"):
            if filter != nil {
                clearFilter()
            } else if several != nil {
                several = nil
            } else {
                return .close
            }
        default: break
        }
        return nil
    }

    private mutating func enter() -> Effect? {
        switch focus {
        case .views, .categories, .sections: focus = .list
        case .filter: startFilter()
        case .menu: return .viewMenu
        case .reply: return takeReply()
        case .list, .beside:
            if let effectOfChosen { return effectOfChosen }
            return showsMonth ? .say("No reminder on \(chosenDayWords). m sets one.") : nil
        }
        return nil
    }

    /// What Return, or a click on it, does to the chosen row.
    public var effectOfChosen: Effect? {
        guard let row = chosen(in: front) else { return nil }
        return front == Self.usage ? usageEffect(on: row) : .itemMenu
    }

    private mutating func move(_ by: Int) {
        switch focus {
        case .views: goToView(by, isRound: false, inHeading: false)
        case .categories: stepCategory(by)
        case .beside: beside.move(by: by)
        case .sections: goToSection(by)
        case .filter, .list, .menu, .reply:
            focus = .list
            step(by)
        }
    }

    /// The same, but by its reminders where `j` and `k` go by the month's weeks,
    /// and on into the next group of Keys.
    private mutating func moveRow(_ by: Int) {
        guard showsMonth || front == Self.keys, focus != .views, focus != .beside else { return move(by) }
        focus = .list
        stepRow(by, crossesGroups: true)
    }

    /// Moves on from a missing item to what is in its place.
    private mutating func takesPlace() -> Bool {
        let rows = sections(of: front).flatMap(\.stops)
        guard isMissing, let at = places[front]?.at, !rows.isEmpty else { return false }
        choose(rows[min(at, rows.count - 1)].id, in: front)
        return true
    }

    /// The row this many on, or in Reminders' month the week.
    private mutating func step(_ by: Int) {
        if showsMonth { moveDay(.day, 7 * by) } else { stepRow(by) }
    }

    /// Chooses the row this many on, a board's within its column, a table's
    /// and Slack's within its section and one of Keys within its group unless it
    /// `crossesGroups`.
    private mutating func stepRow(_ by: Int, crossesGroups: Bool = false) {
        if showsMap { return stepNode(by) }
        if takesPlace() { return }
        let staysInSection = isBoard(front) || isTable(front) || showsSlack || front == Self.keys && isAlone && !crossesGroups
        let rows = staysInSection ? column(by: 0)?.stops ?? [] : sections(of: front).flatMap(\.stops)
        if showsMonth, chosen(in: front) == nil {
            // From a day with none, the nearest that way.
            let start = chosenDay
            let isBefore = { (row: Row) in Core.date(row.time ?? 0) < start }
            let nearest = by > 0 ? rows.first { !isBefore($0) } : rows.last(where: isBefore)
            if let nearest { choose(nearest.id, in: front) }
            return
        }
        guard let now = chosen(in: front), let at = rows.firstIndex(where: { $0.id == now.id })
        else { return }
        // The Notifications go round, as in a terminal.
        let isRound = front == Self.notifications && abs(by) == 1
        let to = isRound ? (at + by + rows.count) % rows.count : min(max(at + by, 0), rows.count - 1)
        choose(rows[to].id, in: front)
    }

    /// The section this many on from the chosen row's.
    func column(by: Int) -> Section? {
        let sections = sections(of: front)
        guard let now = chosen(in: front),
            let at = sections.firstIndex(where: { $0.rows.contains { $0.id == now.id } }),
            sections.indices.contains(at + by)
        else { return nil }
        return sections[at + by]
    }

    private mutating func sideways(_ by: Int) -> Effect? {
        if showsMonth, focus != .views {
            moveDay(.day, by)
            return nil
        }
        if front == Self.calendar, focus != .views { return moveCalendar(by: by) }
        if focus == .list, moveAlongDone(by) { return nil }
        if showsMap, focus == .list {
            crossNode(by)
            return nil
        }
        if front == Self.settings, focus == .list || focus == .categories {
            stepCategory(by)
            return nil
        }
        if focus == .list, front == Self.resources {
            openChosenTab(by > 0)
            return nil
        }
        if focus == .list, takesPlace() { return nil }
        if showsSlack {
            goAcross(by)
            return nil
        }
        guard focus == .list, Self.columned.contains(front), let now = chosen(in: front),
            let at = column(by: 0)?.rows.firstIndex(where: { $0.id == now.id }), let next = column(by: by)
        else { return nil }
        choose(next.rows[front == Self.keys ? 0 : min(at, next.rows.count - 1)].id, in: front)
        return nil
    }

    /// The PRs merged and the tickets closed this week stand in a row, which
    /// `h` and `l` go along, `h` from its first to the columns.
    private mutating func moveAlongDone(_ by: Int) -> Bool {
        guard [Self.prs, Self.tickets].contains(front), isAlone, let now = chosen(in: front),
            now.board?.column == .merged || now.stands?.column == .closed,
            let rows = column(by: 0)?.rows, let at = rows.firstIndex(where: { $0.id == now.id }),
            rows.indices.contains(at + by)
        else { return false }
        choose(rows[at + by].id, in: front)
        return true
    }

    private mutating func end(_ way: Int) {
        switch focus {
        case .views: listed.last.map { show(way > 0 ? $0.id : Self.tabs) }
        case .beside: beside.move(by: way > 0 ? beside.last : -beside.top)
        case .sections: goToSection(way * sections(of: front).count)
        case .categories, .filter, .list, .menu, .reply:
            if showsMap { return endNode(way) }
            let all = sections(of: front).flatMap(\.stops)
            let rows = isTable(front) || showsSlack ? column(by: 0)?.stops ?? [] : all
            if let row = way > 0 ? rows.last : rows.first { choose(row.id, in: front) }
        }
    }

    /// Half a page: of the pane beside while it has the keys or is longer
    /// than it shows, else of the list.
    private mutating func half(_ way: Int) -> Effect? {
        if focus == .views { return nil }
        if page != nil { return .scrollPageHalf(way) }
        if focus == .sections {
            goToSection(way * max(1, shownRows))
        } else if focus == .beside || focus == .reply || hasBeside && beside.last > 0 {
            beside.moveHalf(way)
        } else if focus == .categories {
            // A category's row is half as tall as an option's.
            stepCategory(way * max(1, shownRows))
        } else if showsMonth {
            // Half of the month's six weeks.
            step(3 * way)
        } else {
            step(way * max(1, shownRows / 2))
        }
        return nil
    }

    private mutating func scrollBeside(_ by: Int) -> Effect? {
        scrollBeside(by: by)
        return page == nil ? nil : .scrollPage(by)
    }

    private mutating func tab(_ way: Int) {
        if let several, let at = several.views.firstIndex(of: front) {
            return show(several.views[(at + way + several.views.count) % several.views.count])
        }
        // Each section of the list is a stop of its own.
        if focus == .list, !showsOneCategory, !showsSlack, let next = column(by: way), let first = next.stops.first {
            return choose(first.id, in: front)
        }
        let at = stops.firstIndex(of: focus) ?? 0
        focus = stops[(at + way + stops.count) % stops.count]
        let sections = sections(of: front)
        if focus == .list, !showsOneCategory, !showsSlack, let row = (way > 0 ? sections.first : sections.last)?.stops.first {
            choose(row.id, in: front)
        }
    }

    /// The key after a `C-w` pressed in the page beside: whether it was
    /// mission control's, the page having any other.
    public mutating func pressAfterChoosing(inPage key: Key?) -> Bool {
        isChoosingPane = false
        guard let key, !key.mods.ctrl, !key.mods.alt, case .char(let char) = key.code, "hjklwW".unicodeScalars.contains(char)
        else { return false }
        _ = goToPane(key)
        return true
    }

    /// The second key of `C-w`: whether it was one.
    private mutating func goToPane(_ key: Key) -> Bool {
        guard case .char(let char) = key.code, !key.mods.alt else { return false }
        let panes = [Focus.views] + panesAcross
        let at = panes.firstIndex(of: focus == .reply ? .beside : focus) ?? panes.firstIndex(of: .list) ?? 0
        switch char {
        case "h": focus = panes[max(at - 1, 0)]
        case "l": focus = panes[min(at + 1, panes.count - 1)]
        case "w": focus = panes[(at + 1) % panes.count]
        case "W": focus = panes[(at + panes.count - 1) % panes.count]
        case "j" where canSkipSections, "k" where canSkipSections:
            if showsSlack { goToSection(char == "j" ? 1 : -1) }
            else if let row = column(by: char == "j" ? 1 : -1)?.stops.first { choose(row.id, in: front) }
        default: return false
        }
        return true
    }

    /// The panes of the view in front, from the left.
    var panesAcross: [Focus] {
        (showsCategories ? [.categories] : []) + (showsSlack ? [.sections] : []) + [.list] + (hasBeside ? [.beside] : [])
    }

    /// Whether the view in front stacks more than one section in its list.
    public var canSkipSections: Bool {
        let isInColumns = isBoard(front) || ([Self.prs, Self.tickets].contains(front) && isAlone)
        return !isInColumns && sections(of: front).count > 1
    }

    private mutating func goToView(_ by: Int, isRound: Bool = true, inHeading: Bool = true) {
        let its = headings.first { $0.views.contains { $0.id == front } }?.views ?? []
        let views = inHeading ? its : listed
        guard let at = views.firstIndex(where: { $0.id == front }) else { return }
        let to = at + by
        guard isRound || views.indices.contains(to) else { return }
        show(views[(to + views.count) % views.count].id)
    }

    private mutating func goToHeading(_ by: Int) {
        let headings = headings
        let at = headings.firstIndex { $0.views.contains { $0.id == front } } ?? 0
        show(headings[(at + by + headings.count) % headings.count].views[0].id)
    }

    /// Whether the chosen row's details are beside it, from what the view
    /// itself holds.
    private var hasDetails: Bool { isAlone && front == Self.usage && chosen(in: front) != nil }

    /// Whether a resize key has an edge to move: the list of views keeps the
    /// keys it moves by, whatever is bound to them.
    private func hasEdge(for key: Key) -> Bool {
        if focus != .views { return hasBeside }
        if case .function = key.code { return true }
        return key.mods.alt
    }

    /// As many of a terminal's columns as a pane resize key moves an edge.
    private mutating func resize(_ columns: Int) {
        let by = Double(columns) * 7
        if focus == .views {
            resizeViews(to: widths.views + by)
        } else if hasBeside {
            let isTable = Self.tables.contains(front)
            resizeList(to: isTable ? besideWidth - by : widths.list(front) + by)
        }
    }
}
