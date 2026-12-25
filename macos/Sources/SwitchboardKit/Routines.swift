import Foundation

/// The Routines view's list as the app draws it (board 256): a row a routine
/// under its section, then the week's runs, a row a routine and a column a
/// day.
public struct RoutinesTable: Equatable {
    public enum Mark: Equatable { case repeats, once, ranOnce, paused, failed, waiting, running }

    public struct Row: Equatable, Identifiable {
        public let id: String
        public let name: String
        public let mark: Mark
        public let schedule: String
        /// Its last run: how it went, and when, with why one failed.
        public let last: Core.RoutineOutcome?
        public let lastWords: String
        public let next: String
        public let isOn: Bool
    }

    public struct Section: Equatable {
        public let title: String
        public let rows: [Row]
    }

    public struct Day: Equatable {
        public let title: String
        public let isToday: Bool
    }

    public struct Week: Equatable {
        public struct Row: Equatable, Identifiable {
            public let id: String
            public let name: String
            /// Each day's runs.
            public let days: [[Core.RoutineRuns]]
            public let isPaused: Bool
        }

        public let range: String
        public let days: [Day]
        public let rows: [Row]

        public func has(_ outcome: Core.RoutineOutcome) -> Bool {
            rows.contains { $0.days.joined().contains { $0.outcome == outcome } }
        }
    }

    public let sections: [Section]
    public let week: Week

    public init(_ listing: MissionControl.Listing, now: Date = .now, in calendar: Calendar = .current) {
        let told = listing.sections.flatMap(\.rows)
        sections = listing.sections.map { section in
            Section(title: section.title, rows: section.rows.compactMap { Self.row(of: $0, now, calendar) })
        }
        week = Week(
            of: told.compactMap { row in
                row.routine.map { Week.Row(id: row.id, name: row.title, days: $0.week, isPaused: $0.paused) }
            }, now, calendar)
    }

    private static func row(of row: MissionControl.Row, _ now: Date, _ calendar: Calendar) -> Row? {
        guard let routine = row.routine else { return nil }
        let last = routine.runs.first
        let lastWords = last.map { run in
            let when = Core.stamp(run.at, now: now, in: calendar, hasTime: false)
            return run.outcome == .failed && !run.words.isEmpty ? "\(when), \(run.words)" : when
        }
        let next = row.time.map { Core.stamp($0, now: now, in: calendar) } ?? "None"
        return Row(
            id: row.id, name: row.title, mark: mark(of: routine, hasNext: row.time != nil),
            schedule: routine.schedule, last: routine.going == nil ? last?.outcome : nil,
            lastWords: routine.going.map { $0 == .running ? "Running…" : "About to run" } ?? lastWords ?? "None yet",
            next: routine.paused ? "Paused" : next, isOn: !routine.paused)
    }

    private static func mark(of routine: Core.Routine, hasNext: Bool) -> Mark {
        switch routine.going {
        case .running: .running
        case .waiting: .waiting
        case nil where routine.paused: .paused
        case nil where routine.runs.first?.outcome == .failed: .failed
        case nil where routine.repeats: .repeats
        case nil: hasNext ? .once : .ranOnce
        }
    }
}

extension RoutinesTable.Week {
    init(of rows: [Row], _ now: Date, _ calendar: Calendar) {
        var weeks = Calendar(identifier: .iso8601)
        (weeks.timeZone, weeks.locale) = (calendar.timeZone, calendar.locale)
        let monday = weeks.dateInterval(of: .weekOfYear, for: now)?.start ?? now
        let dates = (0..<7).compactMap { weeks.date(byAdding: .day, value: $0, to: monday) }
        let style = Core.style(in: calendar)
        days = dates.map {
            RoutinesTable.Day(title: $0.formatted(style.weekday(.abbreviated)), isToday: weeks.isDate($0, inSameDayAs: now))
        }
        range = [dates.first, dates.last].compactMap { $0?.formatted(style.month(.abbreviated).day()) }
            .joined(separator: " – ")
        self.rows = rows
    }
}

/// The chosen routine, beside the list.
public struct RoutineDetail: Equatable {
    public struct Run: Equatable {
        public let outcome: Core.RoutineOutcome
        /// When it ran and its reply's first line, or why it failed.
        public let words: String
        /// How long it took and what it cost, empty for one that didn't run.
        public let took: String
    }

    public struct Output: Equatable {
        public let line: String
        public let text: String?
        /// Why the run failed.
        public let failed: String?
    }

    public let name: String
    /// Its schedule and its directory.
    public let about: String
    public let prompt: String
    public let tools: [String]
    /// None before a run.
    public let output: Output?
    public let runs: [Run]
    public let runsThisWeek: Int

    public init?(_ row: MissionControl.Row, now: Date = .now, in calendar: Calendar = .current) {
        guard let routine = row.routine else { return nil }
        (name, prompt, tools) = (row.title, routine.prompt, routine.tools)
        about = "\(routine.schedule) · \(routine.directory)"
        let when = { (run: Core.RoutineRun) in Core.stamp(run.at, now: now, in: calendar) }
        runs = routine.runs.map { run in
            Run(
                outcome: run.outcome, words: run.words.isEmpty ? when(run) : "\(when(run)), \(run.words)",
                took: run.took)
        }
        runsThisWeek = routine.week.joined().reduce(0) { $0 + $1.count }
        output = routine.runs.first { $0.outcome != .skipped }.map { run in
            Output(
                line: [when(run), run.took].filter { !$0.isEmpty }.joined(separator: " · "),
                text: routine.output, failed: run.outcome == .failed ? run.words : nil)
        }
    }
}

extension Core.RoutineRun {
    var took: String {
        let hasNotStarted = outcome == .failed && seconds == 0 && spent == 0
        if outcome == .skipped || hasNotStarted { return "" }
        let (minutes, rest) = (seconds / 60, seconds % 60)
        let length =
            switch seconds {
            case ..<60: "\(seconds)s"
            case ..<3600: rest == 0 ? "\(minutes)m" : "\(minutes)m \(rest)s"
            default: "\(minutes / 60)h \(minutes % 60)m"
            }
        return "\(length) · \(Core.dollars(spent))"
    }
}

extension Core {
    static func style(in calendar: Calendar) -> Date.FormatStyle {
        Date.FormatStyle(locale: calendar.locale ?? .current, calendar: calendar, timeZone: calendar.timeZone)
    }

    /// When a run was or is due: today's its time, one of the days around it
    /// its weekday, with the time unless `hasTime` is off, and any other its
    /// date.
    static func stamp(
        _ at: Millis, now: Date, in calendar: Calendar, hasTime: Bool = true
    ) -> String {
        let date = Date(timeIntervalSince1970: Double(at) / 1000)
        let style = style(in: calendar)
        let time = date.formatted(style.hour().minute())
        if calendar.isDate(date, inSameDayAs: now) { return time }
        let away = calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: now), to: calendar.startOfDay(for: date)
        ).day ?? 0
        // A weekday a week away is today's own.
        guard abs(away) < 7 else { return date.formatted(style.month(.abbreviated).day()) }
        let day = date.formatted(style.weekday(.abbreviated))
        return hasTime ? "\(day) \(time)" : day
    }
}

// MARK: What is done to them

extension Core.Offer {
    /// Whether it is a view's own option, by what it does there.
    public func does(_ act: String) -> Bool { choices["act"]?.first?.value == act }
}

extension MissionControl {
    public static let routines: Core.ViewId = "routines"

    /// The first of these a routine's menu offers now, by what it does there.
    public func offer(_ acts: [String], of row: String) -> Core.Offer? {
        let items = parts.views[Self.routines]?.groups.flatMap(\.items) ?? []
        let offers = items.first { $0.id == row }?.offers ?? []
        return acts.lazy.compactMap { act in offers.first { $0.allowed && $0.does(act) } }.first
    }

    /// Does the first of these a routine's menu offers.
    public func take(_ acts: [String], of row: String) -> Effect? {
        offer(acts, of: row).map { .take($0, on: .item(view: Self.routines, item: row)) }
    }

    public static let newRoutine = Effect.takeFromMenu("new", of: routines)

    /// What a key of the Routines view's own does, as in a terminal.
    func routineEffect(of key: Key) -> Effect? {
        if key.code == .char("n") { return Self.newRoutine }
        guard let row = chosen(in: Self.routines) else { return nil }
        switch key.code {
        case .char("r"): return take(["run-now"], of: row.id)
        case .char("e"): return take(["edit"], of: row.id)
        case .char("p"): return take(["pause", "resume"], of: row.id)
        case .char("x"): return take(["delete"], of: row.id)
        case .char("o"):
            return take(["open-session"], of: row.id)
                ?? .say("\(row.title) has no session yet: its first run makes one.")
        default: return nil
        }
    }
}
