import Foundation

/// The Usage view as the app draws it (board 265): a chart of what each tab,
/// session or service used over today or the week, the limits and the requests
/// under it, and the chosen section's table with the chosen row's details
/// beside.
public struct UsageBoard: Equatable {
    public enum Section: String, CaseIterable, Equatable {
        case tabs = "Tabs"
        case services = "Services"
        case sessions = "Sessions"
    }

    /// One color of the chart, by its place among the colors.
    public struct Series: Equatable, Identifiable {
        public let id: String
        public let name: String
        /// None for the rest of them together.
        public let color: Int?
    }

    public struct Part: Equatable {
        public let series: Series
        public let from: Double
        public let to: Double
    }

    /// A step's bar, its parts from the bottom.
    public struct Bar: Equatable, Identifiable {
        public let id: Int
        public let start: Date
        public let end: Date
        public let words: String
        public let parts: [Part]
        /// The row with the most of it, of those a filter leaves.
        public let most: String?
        public var total: Double { parts.last?.to ?? 0 }
    }

    public struct Tick: Equatable {
        public let at: Date
        public let words: String
    }

    public struct Chart: Equatable {
        public let title: String
        public let about: String
        /// What it says with nothing in it.
        public let empty: String
        public let series: [Series]
        public let bars: [Bar]
        public let ticks: [Tick]
        public let isMoney: Bool

        public func words(_ amount: Double) -> String {
            isMoney ? Core.dollars(amount) : Int(amount.rounded()).formatted()
        }
    }

    public struct Row: Equatable, Identifiable {
        public let id: String
        public let name: String
        /// Its color in the chart, none for one the chart has no color for.
        public let color: Int?
        public let amount: String
        public let share: String
    }

    public struct Table: Equatable {
        /// The names of its first two columns.
        public let columns: [String]
        public let rows: [Row]
        public let total: String
    }

    public struct Fact: Equatable {
        public let name: String
        public let words: String
    }

    public struct Detail: Equatable {
        public let name: String
        /// The open tab's number, which its key goes by.
        public let number: Int?
        public let facts: [Fact]
        /// What it is made of: a tab's sessions, a service's callers.
        public let listTitle: String
        public let list: [Fact]
    }

    public struct Limit: Equatable, Identifiable {
        public let id: String
        public let name: String
        public let used: Double
        public let state: Core.LimitState
        public let line: String
    }

    public struct Service: Equatable, Identifiable {
        public let id: String
        public let name: String
        public let how: String
        /// Each step's share of its busiest.
        public let steps: [Double]
        public let count: String
    }

    public struct Services: Equatable {
        public let about: String
        /// The names of its last two columns.
        public let columns: [String]
        public let rows: [Service]
    }

    public let section: Section
    public let chart: Chart
    public let table: Table
    public let detail: Detail?
    public let limits: [Limit]
    /// Those a filter leaves; none with none of them, or while requests
    /// aren't counted.
    public let services: Services?

    public init?(_ control: MissionControl, _ listing: MissionControl.Listing, now: Date = .now, in calendar: Calendar = .current) {
        guard case .usage(let usage) = control.parts.views[MissionControl.usage]?.holds, let charts = usage.charts
        else { return nil }
        let isWeek = control.isUsageOfWeek
        let span = isWeek ? charts.week : charts.today
        let when = When(now: now, calendar: calendar, isWeek: isWeek)
        section = listing.sections.first { $0.rows.contains { $0.id == listing.chosen?.id } }
            .flatMap { Section(rawValue: $0.title) } ?? .tabs
        let uses = span.uses(of: section)
        let colors = Self.colors(charts.today.uses(of: section), charts.week.uses(of: section))
        let color = isWeek ? colors.week : colors.today
        let shown = Set(listing.sections.flatMap(\.rows).map(\.id))
        chart = Chart(section, uses, of: span, color, shown, when)
        let total = uses.reduce(0) { $0 + $1.amount }
        let words = chart.words
        table = Table(
            columns: [section.one, section == .services ? "Requests" : "Spend"],
            rows: uses.filter { shown.contains($0.id) }.map { use in
                Row(
                    id: use.id, name: use.name, color: color[use.id], amount: words(use.amount),
                    share: total > 0 ? "\(Int((use.amount / total * 100).rounded()))%" : "")
            },
            total: words(total))
        detail = listing.chosen.flatMap { Detail(of: $0, in: span, when) }
        limits = usage.limits.map { Limit($0, when) }
        services = span.requests.flatMap { Services($0, shown, isWeek: isWeek) }
    }

    // MARK: Colors

    /// As many as the chart tells apart.
    public static let mostColors = 8

    /// Each one's color, which it keeps from today to the week: those with the
    /// most have one, in the order they began, and the rest share a gray.
    static func colors(_ today: [Use], _ week: [Use]) -> (today: [String: Int], week: [String: Int]) {
        let ofToday = colors(today, keeping: [:])
        return (ofToday, colors(week, keeping: ofToday))
    }

    private static func colors(_ uses: [Use], keeping kept: [String: Int]) -> [String: Int] {
        let used = uses.filter { $0.amount > 0 }
        let count = used.count > mostColors ? mostColors - 1 : used.count
        let top = used.sorted { $0.amount > $1.amount }.prefix(count)
            .sorted { ($0.since ?? .max, $0.id) < ($1.since ?? .max, $1.id) }
        var colors = kept.filter { id, _ in top.contains { $0.id == id } }
        let taken = Set(colors.values)
        var free = (0..<mostColors).filter { !taken.contains($0) }[...]
        for use in top where colors[use.id] == nil { colors[use.id] = free.popFirst() }
        return colors
    }

    /// What one of a section used.
    struct Use: Equatable {
        let id: String
        let name: String
        let amount: Double
        let since: Core.Millis?
        /// How much in each step it used any in.
        let steps: [Int: Double]
    }

    /// How it says when things were.
    struct When {
        let now: Date
        let calendar: Calendar
        let isWeek: Bool

        func date(_ at: Core.Millis) -> Date { Date(timeIntervalSince1970: Double(at) / 1000) }
        private var style: Date.FormatStyle { Core.style(in: calendar) }
        /// Its time, without the half of the day a 12-hour clock says.
        func hour(_ date: Date) -> String {
            date.formatted(style.hour().minute()).trimmingCharacters(in: .letters.union(.whitespaces))
        }
        func weekday(_ date: Date) -> String { date.formatted(style.weekday(.abbreviated)) }
        func day(_ date: Date) -> String { date.formatted(style.month(.abbreviated).day()) }
        func stamp(_ at: Core.Millis) -> String { Core.stamp(at, now: now, in: calendar) }
    }
}

extension UsageBoard.Section {
    /// What one of them is called.
    var one: String {
        switch self {
        case .tabs: "Tab"
        case .services: "Service"
        case .sessions: "Session"
        }
    }
}

extension Core.UsageSpan {
    func uses(of section: UsageBoard.Section) -> [UsageBoard.Use] {
        switch section {
        case .tabs:
            var steps: [Core.ItemId: [Int: Double]] = [:]
            for session in sessions { steps[session.ranIn, default: [:]].merge(session.spentIn, uniquingKeysWith: +) }
            return tabs.map {
                UsageBoard.Use(id: $0.id, name: $0.name, amount: $0.spent, since: $0.since, steps: steps[$0.id] ?? [:])
            }
        case .sessions:
            return sessions.map {
                UsageBoard.Use(id: $0.id, name: $0.title, amount: $0.spent, since: $0.since, steps: $0.spentIn)
            }
        case .services:
            return (requests?.services ?? []).map { service in
                let steps = service.steps.enumerated().filter { $0.element > 0 }.map { ($0.offset, Double($0.element)) }
                return UsageBoard.Use(
                    id: service.id, name: service.name, amount: Double(service.count), since: nil,
                    steps: Dictionary(uniqueKeysWithValues: steps))
            }
        }
    }
}

extension Core.SessionUse {
    var spentIn: [Int: Double] { Dictionary(steps.map { ($0.step, $0.spent) }, uniquingKeysWith: +) }
}

// MARK: The chart

extension UsageBoard.Chart {
    init(
        _ section: UsageBoard.Section, _ uses: [UsageBoard.Use], of span: Core.UsageSpan, _ colors: [String: Int],
        _ shown: Set<String>, _ when: UsageBoard.When
    ) {
        isMoney = section != .services
        let starts = ((isMoney ? span.steps : span.requests?.steps) ?? []).map(when.date)
        let each: (component: Calendar.Component, count: Int) =
            when.isWeek ? (.day, 1) : isMoney ? (.minute, 15) : (.hour, 1)
        let end = { (start: Date) in
            when.calendar.date(byAdding: each.component, value: each.count, to: start) ?? start
        }
        title =
            switch (isMoney, when.isWeek) {
            case (true, false): "Spend by Quarter Hour"
            case (true, true): "Spend by Day"
            case (false, false): "Requests by Hour"
            case (false, true): "Requests by Day"
            }
        empty = "Nothing \(isMoney ? "spent" : "asked") yet \(when.isWeek ? "this week" : "today")"
        let range =
            when.isWeek
            ? [starts.first, starts.last].compactMap { $0.map(when.day) }
            : [starts.first, when.now].compactMap { $0.map(when.hour) }
        about = "\(isMoney ? "Interactive sessions" : "To services outside this computer"), \(range.joined(separator: " to "))"

        let named = uses.compactMap { use in
            colors[use.id].map { UsageBoard.Series(id: use.id, name: use.name, color: $0) }
        }.sorted { ($0.color ?? 0) < ($1.color ?? 0) }
        let others = uses.filter { colors[$0.id] == nil && $0.amount > 0 }
        let rest = UsageBoard.Series(id: "others", name: "\(others.count) others", color: nil)
        series = others.isEmpty ? named : named + [rest]
        let byId = Dictionary(uses.map { ($0.id, $0) }) { first, _ in first }

        bars = starts.enumerated().map { at, start in
            var (top, parts) = (0.0, [UsageBoard.Part]())
            let add = { (series: UsageBoard.Series, amount: Double) in
                guard amount > 0 else { return }
                parts.append(UsageBoard.Part(series: series, from: top, to: top + amount))
                top += amount
            }
            for one in named { add(one, byId[one.id]?.steps[at] ?? 0) }
            add(rest, others.reduce(0) { $0 + ($1.steps[at] ?? 0) })
            let end = end(start)
            let most = uses.filter { shown.contains($0.id) && ($0.steps[at] ?? 0) > 0 }
                .max { ($0.steps[at] ?? 0) < ($1.steps[at] ?? 0) }
            return UsageBoard.Bar(
                id: at, start: start, end: end,
                words: when.isWeek
                    ? "\(when.weekday(start)), \(when.day(start))" : "\(when.hour(start)) to \(when.hour(end))",
                parts: parts, most: most?.id)
        }

        if when.isWeek {
            ticks = bars.map {
                UsageBoard.Tick(at: $0.start.addingTimeInterval($0.end.timeIntervalSince($0.start) / 2), words: when.weekday($0.start))
            }
        } else {
            // An hour's label takes more than a quarter hour's room.
            let labeled = isMoney && starts.count > 8 ? starts.dropLast() : starts[...]
            let hours = labeled.filter { when.calendar.component(.minute, from: $0) == 0 }
            let apart = max(1, (hours.count + 7) / 8)
            ticks = stride(from: 0, to: hours.count, by: apart).map {
                UsageBoard.Tick(at: hours[$0], words: when.hour(hours[$0]))
            }
        }
    }
}

// MARK: What is beside and under it

extension UsageBoard.Detail {
    init?(of row: MissionControl.Row, in span: Core.UsageSpan, _ when: UsageBoard.When) {
        typealias Fact = UsageBoard.Fact
        func spending(_ since: Core.Millis?, _ rate: Double?, _ models: [Core.ModelUse], _ turns: Int?) -> [Fact] {
            let total = models.reduce(0) { $0 + $1.spent }
            let most = models.max { $0.spent < $1.spent }.map { most in
                "\(most.name), \(Int((most.spent / total * 100).rounded()))%"
            }
            return [
                since.map { Fact(name: "Since", words: when.stamp($0)) },
                rate.map { Fact(name: "Rate", words: "\(Core.dollars($0)) an hour") },
                most.map { Fact(name: "Model", words: $0) },
                turns.map { Fact(name: "Turns", words: $0.formatted()) },
            ].compactMap { $0 }
        }
        (name, number) = (row.title, row.target == .nothing ? nil : row.number)
        if let tab = span.tabs.first(where: { $0.id == row.id }) {
            let its = span.sessions.filter { $0.ranIn == tab.id }
            let models = Dictionary(its.flatMap(\.models).map { ($0.name, $0.spent) }, uniquingKeysWith: +)
                .map { Core.ModelUse(name: $0.key, spent: $0.value) }.sorted { $0.name < $1.name }
            let turns = its.compactMap(\.turns)
            facts = spending(tab.since, tab.rate, models, turns.isEmpty ? nil : turns.reduce(0, +))
            listTitle = "Its Sessions"
            list = its.map { Fact(name: $0.title, words: Core.dollars($0.spent)) }
        } else if let session = span.sessions.first(where: { $0.id == row.id }) {
            facts = [Fact(name: "Tab", words: session.tabName)]
                + spending(session.since, session.rate, session.models, session.turns)
                + (session.context.map { [Fact(name: "Context", words: "\(Int($0.rounded()))% full")] } ?? [])
            (listTitle, list) = ("Its Models", session.models.map { Fact(name: $0.name, words: Core.dollars($0.spent)) })
        } else if let service = span.requests?.services.first(where: { $0.id == row.id }) {
            facts = service.protocols.map { Fact(name: $0.name, words: $0.count.formatted()) }
            (listTitle, list) = ("Made By", service.sources.map { Fact(name: $0.name, words: $0.count.formatted()) })
        } else {
            return nil
        }
    }
}

extension UsageBoard.Limit {
    init(_ limit: Core.Limit, _ when: UsageBoard.When) {
        (id, used, state) = (limit.key, limit.used, limit.state)
        name =
            switch limit.key {
            case "five_hour": "5-Hour Limit"
            case "seven_day": "Weekly Limit"
            case "spend_limit": "Spend Limit"
            default: limit.name
            }
        line = [
            limit.resetsAt.map { "Resets \(when.stamp($0))" },
            limit.pace.map { "\(Int($0.rounded()))% by then at this pace" },
        ].compactMap { $0 }.joined(separator: " · ")
    }
}

extension UsageBoard.Services {
    init?(_ requests: Core.Requests, _ shown: Set<String>, isWeek: Bool) {
        let left = requests.services.filter { shown.contains($0.id) }
        if left.isEmpty { return nil }
        let total = requests.services.reduce(0) { $0 + $1.count }
        let services = requests.services.count
        about = "\(total.formatted()) \(isWeek ? "this week" : "today"), to \(services) service\(services == 1 ? "" : "s")"
        columns = isWeek ? ["By Day", "Week"] : ["By Hour", "Today"]
        rows = left.map { service in
            let busiest = Double(max(1, service.steps.max() ?? 0))
            return UsageBoard.Service(
                id: service.id, name: service.name,
                how: service.protocols.map { "\($0.name) \($0.count.formatted())" }.joined(separator: " · "),
                steps: service.steps.map { Double($0) / busiest }, count: service.count.formatted())
        }
    }
}

// MARK: Its rows

extension MissionControl {
    public static let usage: Core.ViewId = "usage"

    private var usageCharts: Core.UsageCharts? {
        guard case .usage(let usage) = parts.views[Self.usage]?.holds else { return nil }
        return usage.charts
    }

    /// The tabs, then the services, then the sessions, as `j` goes through
    /// them in a terminal.
    func usageSections() -> [Section] {
        guard let charts = usageCharts else { return [] }
        let span = isUsageOfWeek ? charts.week : charts.today
        let tabs = span.tabs.map { tab in
            usageRow(tab.id, tab.name, Core.dollars(tab.spent), number: tab.number, of: tab.tab)
        }
        let services = (span.requests?.services ?? []).map { service in
            let made = (service.protocols + service.sources).map(\.name)
            return usageRow(service.id, service.name, service.count.formatted(), of: nil, words: made)
        }
        let sessions = span.sessions.map { session in
            let tab = span.tabs.first { $0.id == session.ranIn }
            let number = session.tab.flatMap { parts.tabs[$0]?.number } ?? tab?.number
            return usageRow(
                session.id, session.title, Core.dollars(session.spent), number: number, of: session.tab,
                words: [session.tabName])
        }
        let sections: [(UsageBoard.Section, [Row])] = [(.tabs, tabs), (.services, services), (.sessions, sessions)]
        return sections.filter { !$0.1.isEmpty }.map { Section(title: $0.0.rawValue, state: .idle, rows: $0.1) }
    }

    private func usageRow(
        _ id: String, _ name: String, _ right: String, number: Int? = nil, of tab: Core.TabId?, words: [String] = []
    ) -> Row {
        let open = tab.flatMap { parts.tabs[$0] }
        let all = [number.map(String.init) ?? "", name] + words
        return Row(
            id: id, title: name, under: [], right: right, rightState: nil, state: .idle, number: number,
            target: open.map { .tab($0.id) } ?? .nothing, beside: nil, words: all.joined(separator: " ").lowercased())
    }

    /// The line under its title, none before it has been read.
    var usageLine: String? {
        guard let charts = usageCharts else { return nil }
        let (words, span) = isUsageOfWeek ? ("This week", charts.week) : ("Today", charts.today)
        return "\(words) · \(Core.dollars(span.spent)) · Claude Code's estimate at API prices"
    }

    /// What Return does on a row with nothing to do: a service has no menu,
    /// as in a terminal.
    func usageEffect(on row: Row) -> Effect {
        guard row.target == .nothing else { return .itemMenu }
        let isService = row.id.hasPrefix("requests:")
        return .say(isService ? "There is nothing to do with a service." : "That tab has closed.")
    }
}
