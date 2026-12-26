import Foundation

extension Core {
    /// What the Calendar view holds: the days it can show, their dates
    /// `YYYY-MM-DD`.
    public struct CalendarDays: Codable, Equatable {
        public let today: String
        public let days: [CalendarDay]
        /// Why no other day can be shown.
        public let beyond: String

        public func day(_ date: String) -> CalendarDay? { days.first { $0.date == date } }
    }

    public struct CalendarDay: Codable, Equatable {
        public let date: String
        public let events: [Event]
        /// The next working day.
        public let next: NextDay?
        /// What is wrong with it as it was last read.
        public let wrong: String?
    }

    public struct NextDay: Codable, Equatable {
        public let date: String
        public let passesWeekend: Bool
    }

    public struct Event: Codable, Equatable {
        /// The item of the view its menu acts on.
        public let item: ItemId
        public let title: String
        /// The item's, which a filter finds it by too.
        public let detail: String
        public let allDay: Bool
        public let starts: Millis?
        public let ends: Millis?
        public let movedFrom: Millis?
        public let you: EventReply
        /// Whether its invitation can be answered from here.
        public let canAnswer: Bool
        public let call: Call?
        /// Its page in the calendar.
        public let link: String?
        /// By name, unless it is you.
        public let organizer: String?
        public let attendees: [Attendee]
        public let agenda: String
        /// The tickets, PRs and note items it concerns.
        public let work: [EventWork]
    }

    public enum EventReply: String, Codable {
        case going, maybe, yours
        case notGoing = "not_going"
        case notAnswered = "not_answered"

        /// What the menu's `answer-invitation` calls it, for one you can give.
        public var answer: String? {
            switch self {
            case .going: "accepted"
            case .maybe: "tentative"
            case .notGoing: "declined"
            case .notAnswered, .yours: nil
            }
        }

        public var words: String {
            switch self {
            case .going: "Going"
            case .maybe: "Maybe"
            case .notGoing: "Not going"
            case .notAnswered: "Not answered"
            case .yours: "Yours"
            }
        }
    }

    public struct Call: Codable, Equatable {
        public let link: String
        public let place: String

        /// `Meet`, as people call it.
        public var name: String { place == "Google Meet" ? "Meet" : place }
        public var joins: String { name == "Meet" ? "Join the Meet" : "Join Its Call" }
    }

    public struct Attendee: Codable, Equatable {
        public let name: String
        public let reply: EventReply
        public let organizes: Bool
        public let isYou: Bool
    }

    public struct EventWork: Codable, Equatable {
        /// The ticket's or the PR's, none for a note's item.
        public let id: String?
        public let title: String
        public let stands: String
        public let state: ItemState
    }
}

/// Times and dates as a day of the calendar says them, in your own time zone
/// and clock.
public struct DayClock {
    /// The dates the server names are of this calendar, whichever yours is.
    private var calendar = Calendar(identifier: .gregorian)
    private let locale: Locale
    /// Whether its hours go to twelve.
    private let hasHalves: Bool

    public init(in calendar: Calendar = .current, locale: Locale = .current) {
        self.locale = locale
        self.calendar.timeZone = calendar.timeZone
        let hours = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: locale) ?? ""
        hasHalves = hours.contains("a")
    }

    private func date(_ at: Core.Millis) -> Date { Date(timeIntervalSince1970: Double(at) / 1000) }

    private func write(_ date: Date, _ format: String) -> String {
        let writer = DateFormatter()
        (writer.calendar, writer.timeZone, writer.locale) = (calendar, calendar.timeZone, locale)
        writer.dateFormat = format
        return writer.string(from: date)
    }

    /// `9:00`.
    public func time(_ at: Core.Millis) -> String { write(date(at), hasHalves ? "h:mm" : "HH:mm") }

    /// `3:00–4:00`.
    public func range(_ from: Core.Millis, _ to: Core.Millis) -> String { "\(time(from))–\(time(to))" }

    /// `3:00–4:00 PM`, or `11:00 AM–1:00 PM` across noon.
    public func fullRange(_ from: Core.Millis, _ to: Core.Millis) -> String {
        if from == to { return write(date(from), hasHalves ? "h:mm a" : "HH:mm") }
        guard hasHalves else { return range(from, to) }
        let (first, last) = (write(date(from), "a"), write(date(to), "a"))
        let isSameDay = calendar.isDate(date(from), inSameDayAs: date(to))
        return first == last && isSameDay ? "\(range(from, to)) \(last)" : "\(time(from)) \(first)–\(time(to)) \(last)"
    }

    /// `Friday 3:00–4:00 PM`, or `Friday 10:00 PM–Saturday 8:00 AM` over days.
    func spans(_ from: Core.Millis, _ to: Core.Millis) -> String {
        let (first, last) = (write(date(from), "EEEE"), write(date(to), "EEEE"))
        if calendar.isDate(date(from), inSameDayAs: date(to)) { return "\(first) \(fullRange(from, to))" }
        let format = hasHalves ? "h:mm a" : "HH:mm"
        return "\(first) \(write(date(from), format))–\(last) \(write(date(to), format))"
    }

    /// `8 AM`, of an hour of the day.
    public func hour(_ hour: Int) -> String {
        guard let day = calendar.date(from: DateComponents(year: 2026, month: 1, day: 1, hour: hour % 24))
        else { return "" }
        return write(day, hasHalves ? "h a" : "HH:mm")
    }

    /// `Friday, November 6`, and `Friday`, of a day's date.
    public func named(_ day: String) -> String {
        start(of: day).map { write($0, DateFormatter.dateFormat(fromTemplate: "EEEEMMMMd", options: 0, locale: locale) ?? "EEEE, MMMM d") } ?? day
    }
    public func weekday(_ day: String) -> String { start(of: day).map { write($0, "EEEE") } ?? day }

    private func start(of day: String) -> Date? {
        let parts = day.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }

    /// The day this many after another.
    func day(_ by: Int, after day: String) -> String? {
        guard let start = start(of: day), let to = calendar.date(byAdding: .day, value: by, to: start)
        else { return nil }
        let parts = calendar.dateComponents([.year, .month, .day], from: to)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }

    /// The minute of a day its clock shows at a moment, the day's first or
    /// last for one before or after it.
    func minute(_ at: Core.Millis, of day: String) -> Int {
        guard let start = start(of: day) else { return 0 }
        let date = date(at)
        if date < start { return 0 }
        guard calendar.isDate(date, inSameDayAs: start) else { return 24 * 60 }
        let parts = calendar.dateComponents([.hour, .minute], from: date)
        return (parts.hour ?? 0) * 60 + (parts.minute ?? 0)
    }

    /// `45 minutes`, `1 hour 5 minutes`.
    static func length(_ millis: Core.Millis) -> String {
        let minutes = max(1, Int((Double(millis) / 60000).rounded(.up)))
        func counted(_ n: Int, _ unit: String) -> String? { n == 0 ? nil : "\(n) \(unit)\(n == 1 ? "" : "s")" }
        return [counted(minutes / 60, "hour"), counted(minutes % 60, "minute")].compactMap { $0 }
            .joined(separator: " ")
    }
}

/// A day of the calendar as it is drawn (board 260): the hours it shows, and
/// each event a block at its time, those at the same time side by side.
public struct DayTimeline {
    public struct Block: Identifiable {
        public let event: Core.Event
        public let isPast: Bool
        /// Its times, and what there is to know of it now.
        public let line: String
        /// In minutes of the day.
        public let top: Int
        public let bottom: Int
        /// Which of how many it is, of those side by side.
        public fileprivate(set) var lane = 0
        public fileprivate(set) var lanes = 1
        public var id: String { event.item }
    }

    /// An event is drawn as long as this at least, in minutes.
    private static let shortest = 15
    /// The minutes one keeps its lane for at least, so that two short ones, each
    /// drawn tall enough to press, are side by side rather than over each other.
    public static let roomed = 30

    /// The hours drawn: from 8 to 7, and those of any event or now outside.
    public let hours: ClosedRange<Int>
    public let allDay: [Core.Event]
    public let blocks: [Block]
    /// Whether the whole day is past.
    public let isOver: Bool
    /// The minute it is now, on today alone.
    public let now: Int?

    public init(_ events: [Core.Event], on day: String, isToday: Bool, now: Core.Millis, clock: DayClock) {
        let timed = events.compactMap { event -> Block? in
            guard !event.allDay, let starts = event.starts, let ends = event.drawnEnd else { return nil }
            let top = min(clock.minute(starts, of: day), 24 * 60 - Self.shortest)
            return Block(
                event: event, isPast: ends <= now, line: Self.line(event, starts, ends, now: now, clock: clock),
                top: top, bottom: max(clock.minute(ends, of: day), top + Self.shortest))
        }
        blocks = Self.inLanes(timed.sorted { ($0.top, -$0.bottom) < ($1.top, -$1.bottom) })
        allDay = events.filter(\.allDay)
        isOver = clock.minute(now, of: day) == 24 * 60
        self.now = isToday ? clock.minute(now, of: day) : nil
        let from = blocks.map(\.top) + [self.now].compactMap { $0 }
        let to = blocks.map(\.bottom) + [self.now].compactMap { $0 }
        hours = min(8, (from.min() ?? .max) / 60)...min(24, max(19, ((to.max() ?? 0) + 59) / 60))
    }

    private static func line(
        _ event: Core.Event, _ starts: Core.Millis, _ ends: Core.Millis, now: Core.Millis, clock: DayClock
    ) -> String {
        let isOn = starts <= now && now < ends
        let reply: String? =
            switch event.you {
            case .going, .yours: nil
            case .maybe, .notGoing, .notAnswered: event.you.words.lowercased()
            }
        let said = [
            event.ends == nil ? clock.time(starts) : clock.range(starts, ends), event.call?.name, isOn ? "\(DayClock.length(ends - now)) left" : nil,
            event.movedFrom.map { "moved from \(clock.time($0))" }, reply,
        ]
        return said.compactMap { $0 }.joined(separator: " · ")
    }

    /// Blocks that overlap share the width, each in the first lane free.
    private static func inLanes(_ sorted: [Block]) -> [Block] {
        var placed = sorted
        let end = { (its: Block) in max(its.bottom, its.top + roomed) }
        var start = 0
        while start < placed.count {
            var next = start
            var bottom = end(placed[start])
            var lanes: [Int] = []
            while next < placed.count, next == start || placed[next].top < bottom {
                bottom = max(bottom, end(placed[next]))
                let lane = lanes.firstIndex { $0 <= placed[next].top } ?? lanes.count
                if lane == lanes.count { lanes.append(0) }
                lanes[lane] = end(placed[next])
                placed[next].lane = lane
                next += 1
            }
            for at in start..<next { placed[at].lanes = lanes.count }
            start = next
        }
        return placed
    }
}

extension Core.Event {
    /// When it ends: one saved with no end is drawn half an hour long.
    var drawnEnd: Core.Millis? { ends ?? starts.map { $0 + 30 * 60_000 } }

    /// Its times on a clock.
    func times(_ clock: DayClock) -> String {
        guard let starts, !allDay else { return "All day" }
        return clock.fullRange(starts, ends ?? starts)
    }

    /// Its day and times, and how far off it is.
    public func when(on day: String, now: Core.Millis, clock: DayClock) -> String {
        guard let starts, let ends = drawnEnd, !allDay else { return "\(clock.weekday(day)) · all day" }
        let times = clock.spans(starts, self.ends ?? starts)
        if ends <= now { return "\(times) · over" }
        if starts <= now { return "\(times) · \(DayClock.length(ends - now)) left" }
        // Past a day off, its day says it.
        return starts - now < 86_400_000 ? "\(times) · in \(DayClock.length(starts - now))" : times
    }

    /// Where it was moved from, and by whom.
    public func moved(clock: DayClock) -> String? {
        guard let movedFrom else { return nil }
        let by = organizer.map { " by \($0.split(separator: " ").first.map(String.init) ?? $0)" } ?? ""
        return "Moved from \(clock.time(movedFrom))\(by)"
    }
}
