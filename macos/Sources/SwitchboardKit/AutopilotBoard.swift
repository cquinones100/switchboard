import Foundation

/// Mission control's Autopilot as board 254 draws it: a column for each place
/// an item stands, with its count, and the skipped ones listed under them.
public struct AutopilotBoard: Equatable {
    /// What an item's card says beside its title.
    public struct Card: Equatable {
        /// Its place in line, or where it stands when no tab has it.
        public let name: String
        /// The open tab's number.
        public let number: Int?
        /// When its tab opened, and when it landed.
        public let started: Core.Millis?
        public let ended: Core.Millis?
        /// Its issue, or its PR once it lands.
        public let about: String?
        public let says: [String]
        /// The items it waits on that are named, and how many more there are.
        public let after: [Core.Blocker]
        public let more: Int
        /// How far along it is, of 1.
        public let progress: Double?
        public let state: Core.ItemState

        /// How long it has worked by `now`, or took.
        public func took(by now: Date) -> String? {
            guard let started else { return nil }
            let end = ended.map { Double($0) / 1000 } ?? now.timeIntervalSince1970
            let minutes = max(0, Int(end - Double(started) / 1000) / 60)
            return minutes < 60 ? "\(minutes)m" : "\(minutes / 60)h \(minutes % 60)m"
        }
    }

    public struct Column: Equatable, Identifiable {
        public let title: String
        public let state: Core.ItemState
        public let rows: [MissionControl.Row]
        public var id: String { title }
    }

    public let columns: [Column]
    public let skipped: [MissionControl.Row]

    /// The server's columns by its names for them, with the board's. One is
    /// left out while it is empty when the terminal's board leaves it out.
    private static let names: [(its: String, title: String, state: Core.ItemState, isKept: Bool)] = [
        ("Next up", "Next", .idle, true), ("Blocked", "Blocked", .idle, false),
        ("Working", "Working", .idle, true), ("Waiting on you", "Needs You", .needsYou, true),
        ("Landing", "Landing", .landing, true), ("Landed", "Landed", .passed, true),
    ]
    private static let skipped = "Skipped"
    /// How many of the items it waits on a card names.
    private static let mostNamed = 3

    public init(_ sections: [MissionControl.Section]) {
        let rows = Dictionary(sections.map { ($0.title, $0.rows) }) { $0 + $1 }
        columns = Self.names.compactMap { name in
            let held = rows[name.its] ?? []
            return held.isEmpty && !name.isKept
                ? nil : Column(title: name.title, state: name.state, rows: held)
        }
        skipped = rows[Self.skipped] ?? []
    }

    static func card(of item: Core.Item, _ work: Core.Work, in column: String, _ parts: Core.Parts) -> Card {
        let tab = work.tab.flatMap { parts.tabs[$0] }
        let isLanded = column == "Landed"
        let isLanding = isLanded || column == "Landing"
        let issue = item.ticket.map { $0.contains("#") ? "Issue \($0.split(separator: "#").last ?? "")" : $0.replacingOccurrences(of: "project:", with: "") }
        var says = [work.priority.map { "Priority \($0)" }]
        if isLanded, let ended = work.ended {
            let when = Core.when(ended)
            let isSpan = when.contains("minute") || when.contains("hour")
            says.append(isSpan ? "\(when) ago" : when)
        } else if column == "Waiting on you", let asks = tab.flatMap(parts.asks) {
            says.append("Asks: \(asks)")
        } else if work.failed || work.place == nil && work.after.isEmpty {
            // One in line says its place, and a blocked one what it is after.
            says.append(sentence(work.says))
        }
        says.append(work.landsBy.map(sentence))
        let states: [String: Core.ItemState] = [
            "Working": .working, "Waiting on you": .needsYou, "Landing": .landing, "Landed": .passed,
        ]
        return Card(
            name: isLanded ? "✓ Merged" : name(work, tab), number: isLanded ? nil : tab?.number,
            started: work.started, ended: work.ended,
            about: isLanding ? tab?.pr?.numbered ?? issue : issue,
            says: says.compactMap { $0 }.filter { !$0.isEmpty },
            after: Array(work.after.prefix(mostNamed)), more: max(0, work.after.count - mostNamed),
            progress: work.progress.map { $0.of == 0 ? 0 : Double($0.done) / Double($0.of) },
            state: work.failed ? .failed : states[column] ?? .idle)
    }

    private static func name(_ work: Core.Work, _ tab: Core.Tab?) -> String {
        if tab != nil { return "" }
        if let place = work.place { return ordinal(place) }
        return work.after.isEmpty ? "" : "Blocked"
    }

    private static func ordinal(_ n: Int) -> String {
        let isTeen = (11...13).contains(n % 100)
        return "\(n)\(isTeen ? "th" : [1: "st", 2: "nd", 3: "rd"][n % 10] ?? "th")"
    }

    static func sentence(_ words: String) -> String { words.prefix(1).uppercased() + words.dropFirst() }
}
