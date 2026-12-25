import Foundation

/// Mission control's Reminders as the app draws it (board 261): what each
/// reminder says, the month with their days, and the chosen one's tab. Made
/// from the core protocol's `reminders` view and the tabs its items lead to.
extension MissionControl {
    /// A month as weeks from Monday, six of them, so its height never changes.
    public struct Month: Equatable {
        public struct Day: Equatable, Identifiable {
            public let id: Date
            public let number: Int
            public let isInMonth: Bool
            public let isToday: Bool
            public let isChosen: Bool
            public let hasReminder: Bool
        }

        public let title: String
        public let weekdays: [String]
        public let weeks: [[Day]]
    }

    /// The chosen reminder's tab, as it is read beside the list.
    public struct RemindedTab: Equatable {
        public let id: Core.TabId
        public let number: Int
        public let name: String
        /// Its number, its repository and its branch.
        public let place: String
        public let claude: Core.ClaudeState
        /// What its Claude is doing, and for how long.
        public let does: String
        public let due: String
        public let isOverdue: Bool
        public let note: String
        /// The reply its last turn ended with.
        public let lastTurn: String?
    }

    static func reminderSections(
        _ items: [Core.Item], tabs: [Core.TabId: Core.Tab], now: Date, in calendar: Calendar
    ) -> [Section] {
        let rows = items.map { row(ofReminder: $0, tab: $0.tab.flatMap { tabs[$0] }, now: now, in: calendar) }
        func section(_ title: String, _ state: Core.ItemState = .idle, _ holds: (Row, Date) -> Bool) -> Section {
            Section(title: title, state: state, rows: rows.filter { holds($0, Core.date($0.time ?? 0)) })
        }
        let isToday = { (at: Date) in calendar.isDate(at, inSameDayAs: now) }
        let isThisMonth = { (at: Date) in calendar.isDate(at, equalTo: now, toGranularity: .month) }
        let sections = [
            section("Overdue", .failed) { row, _ in row.state == .failed },
            section("Today") { $0.state != .failed && isToday($1) },
            section("This Month") { $0.state != .failed && !isToday($1) && isThisMonth($1) },
            section("Later") { $0.state != .failed && !isThisMonth($1) },
        ]
        return sections.filter { !$0.rows.isEmpty }
    }

    private static func row(
        ofReminder item: Core.Item, tab: Core.Tab?, now: Date, in calendar: Calendar
    ) -> Row {
        let at = Core.date(item.time ?? 0)
        let isOverdue = at <= now
        let note = tab?.reminder?.note ?? ""
        let name = tab?.name ?? item.title
        let late = isOverdue ? Core.lasting(from: at, to: now).map { "\($0) late" } ?? "due now" : nil
        let when = [Core.due(at, now: now, in: calendar), late].compactMap { $0 }.joined(separator: " · ")
        let words = [item.title, item.detail, item.searchText, name, note, when]
        return Row(
            id: item.id, title: note.isEmpty ? name : note, under: note.isEmpty ? [when] : [when, name],
            right: "", rightState: nil, state: isOverdue ? .failed : .idle, number: tab?.number,
            target: .item(view: reminders, item: item.id), beside: nil, time: item.time,
            words: words.joined(separator: " ").lowercased())
    }

    /// The line under the view's title.
    var remindersLine: String {
        let rows = itemSections(of: Self.reminders).flatMap(\.rows)
        let overdue = rows.filter { $0.state == .failed }.count
        let count = Core.counted(rows.count, "reminder")
        return overdue == 0 ? count : "\(count) · \(overdue) overdue"
    }

    /// The month of the chosen day.
    public var month: Month {
        let (calendar, now, chosen) = (calendar, now, chosenDay)
        let first = calendar.dateInterval(of: .month, for: chosen)?.start ?? chosen
        let afterMonday = (calendar.component(.weekday, from: first) + 5) % 7
        let reminded = Set(
            sections(of: Self.reminders).flatMap(\.rows).map { calendar.startOfDay(for: Core.date($0.time ?? 0)) })
        let days = (0..<42).map { at -> Month.Day in
            let day = calendar.date(byAdding: .day, value: at - afterMonday, to: first) ?? first
            return Month.Day(
                id: day, number: calendar.component(.day, from: day),
                isInMonth: calendar.isDate(day, equalTo: first, toGranularity: .month),
                isToday: calendar.isDate(day, inSameDayAs: now), isChosen: day == chosen,
                hasReminder: reminded.contains(day))
        }
        let names = calendar.veryShortStandaloneWeekdaySymbols
        return Month(
            title: first.formatted(calendar.style.month(.wide).year()),
            weekdays: Array(names.dropFirst() + names.prefix(1)),
            weeks: stride(from: 0, to: days.count, by: 7).map { Array(days[$0..<$0 + 7]) })
    }

    /// The chosen day, in words.
    public var chosenDayWords: String { chosenDay.formatted(calendar.style.weekday(.wide).month(.wide).day()) }

    /// The tab of the chosen reminder, none on a day without one.
    public var remindedTab: RemindedTab? {
        guard let row = chosen(in: Self.reminders), let at = row.time.map(Core.date),
            let item = parts.views[Self.reminders]?.groups.flatMap(\.items).first(where: { $0.id == row.id }),
            let tab = item.tab.flatMap({ parts.tabs[$0] })
        else { return nil }
        let isOverdue = row.state == .failed
        let since = tab.since.flatMap { Core.lasting(from: Core.date($0), to: now) }
        let late = Core.lasting(from: at, to: now).map { "\($0) late" } ?? "Due now"
        return RemindedTab(
            id: tab.id, number: tab.number, name: tab.name,
            place: ["Tab \(tab.number)", tab.repository, tab.branch].compactMap { $0 }.joined(separator: " · "),
            claude: tab.claude, does: [tab.claude.words, since].compactMap { $0 }.joined(separator: ", "),
            due: isOverdue ? late : Core.when(item.time ?? 0, now: now, in: calendar), isOverdue: isOverdue,
            note: tab.reminder?.note ?? "", lastTurn: tab.lastTurn?.reply)
    }
}

extension Core.ClaudeState {
    var words: String {
        switch self {
        case .waiting: "Waiting on you"
        case .done: "Finished"
        case .working: "Working"
        case .background: "Tasks still running"
        case .idle: "Idle"
        }
    }
}

extension Calendar {
    /// How it writes a date, in its own time zone.
    fileprivate var style: Date.FormatStyle {
        Date.FormatStyle(locale: locale ?? .current, calendar: self, timeZone: timeZone)
    }
}

extension Core {
    static func date(_ at: Millis) -> Date { Date(timeIntervalSince1970: Double(at) / 1000) }

    static func counted(_ n: Int, _ unit: String) -> String { "\(n) \(unit)\(n == 1 ? "" : "s")" }

    /// How long it has been, none for less than a minute.
    static func lasting(from start: Date, to end: Date) -> String? {
        let minutes = Int(end.timeIntervalSince(start) / 60)
        if minutes < 1 { return nil }
        if minutes < 60 { return counted(minutes, "minute") }
        return minutes < 24 * 60 ? counted(minutes / 60, "hour") : counted(minutes / (24 * 60), "day")
    }

    /// When a reminder is due, with as much of its day as tells it.
    static func due(_ at: Date, now: Date, in calendar: Calendar) -> String {
        let style = calendar.style
        let days =
            calendar.dateComponents([.day], from: calendar.startOfDay(for: now), to: calendar.startOfDay(for: at)).day
            ?? 0
        let isIn = { (unit: Calendar.Component) in calendar.isDate(at, equalTo: now, toGranularity: unit) }
        let day =
            switch days {
            case 0: "Today"
            case 1: "Tomorrow"
            case -1: "Yesterday"
            case 2...6: at.formatted(style.weekday(.wide))
            case _ where isIn(.month): at.formatted(style.weekday(.wide).month(.wide).day())
            case _ where isIn(.year): at.formatted(style.month(.wide).day())
            default: at.formatted(style.month(.wide).day().year())
            }
        return "\(day), \(at.formatted(style.hour().minute()))"
    }
}
