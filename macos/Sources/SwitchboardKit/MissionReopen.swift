import Foundation

/// Mission control's Reopen view as the app draws it (board 257): the closed
/// tabs, the past sessions and the worktrees no tab has open, a section each,
/// one of them a table at a time.
extension MissionControl {
    /// What its menu's "Show only tabs" and "Show only sessions" keep, neither
    /// with the worktrees.
    public enum ReopenKind: Equatable {
        case tabs, sessions

        func has(_ kind: Core.Reopens.Kind) -> Bool {
            switch self {
            case .tabs: kind == .tab
            case .sessions: kind == .session
            }
        }
    }

    /// One of its sections, as the list beside the table names it.
    public struct Shelf: Equatable {
        public let title: String
        public let count: Int
        public let rows: [Row]
        public let isChosen: Bool
    }

    /// What its menu has of its own, as the terminal's has it.
    public var reopenOptions: [OptionsMenu.Option] {
        let all: [(String, ReopenKind?)] = [
            ("Show only tabs", .tabs), ("Show only sessions", .sessions), ("Show both tabs and sessions", nil),
        ]
        return all.filter { $0.1 != reopenKind }.map { OptionsMenu.Option($0.0, .reopenOnly($0.1)) }
    }
}

extension Core.Reopens {
    /// Its directory, and the branch it was on.
    public var place: String { [directory, branch].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ") }

    /// When it was open, how many turns it had and what became of its work.
    public func facts(closed: Core.Millis?, now: Date = .now, in calendar: Calendar = .current) -> String {
        let at = { (time: Core.Millis) in Core.clock(time, now: now, in: calendar) }
        let ended = closed.map { "\(kind == .tab ? "closed" : "last used") \(at($0))" }
        let times = [opened.map { "opened \(at($0))" }, ended].compactMap { $0 }.joined(separator: ", ")
        let counted = turns.map { "\($0) turn\($0 == 1 ? "" : "s")" }
        let said = times.prefix(1).uppercased() + times.dropFirst()
        return [said, counted, outcome].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

extension Core {
    /// A time, with its day unless that is today.
    static func clock(_ at: Millis, now: Date, in calendar: Calendar) -> String {
        let date = Date(timeIntervalSince1970: Double(at) / 1000)
        let time = date.formatted(date: .omitted, time: .shortened)
        if calendar.isDate(date, inSameDayAs: now) { return time }
        return "\(date.formatted(.dateTime.month(.abbreviated).day())) \(time)"
    }

    /// How long ago something was, as a table's column says it: minutes and
    /// hours today, else its day.
    public static func past(_ at: Millis, now: Date = .now, in calendar: Calendar = .current) -> String {
        let date = Date(timeIntervalSince1970: Double(at) / 1000)
        let minutes = Int(now.timeIntervalSince(date) / 60)
        if minutes < 1 { return "Now" }
        if minutes < 60 { return "\(minutes) min ago" }
        if calendar.isDate(date, inSameDayAs: now) { return "\(minutes / 60) hr ago" }
        let days = calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)
        ).day ?? 0
        if days == 1 { return "Yesterday" }
        return days < 7
            ? date.formatted(.dateTime.weekday(.wide)) : date.formatted(.dateTime.month(.abbreviated).day())
    }
}
