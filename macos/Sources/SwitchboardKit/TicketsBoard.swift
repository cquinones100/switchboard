import Foundation

/// The Tickets view as the app draws it (board 255): the tickets in columns by
/// where they stand, and under them the ones closed this week.
public struct TicketsBoard: Equatable {
    public struct Column: Equatable {
        public let place: Core.TicketColumn
        public let cards: [Card]
    }

    public struct Card: Equatable, Identifiable {
        /// What is said last of it: the tab on it, or else its PR.
        public enum Foot: Equatable {
            case none
            case tab(number: Int, words: String, state: Core.ItemState)
            /// Its number, and how its checks stand.
            case pr(String, Core.ItemState)
            /// How long since.
            case done(String)
            /// How, and how long since.
            case closed(String, String?)
        }

        /// The row's, which the keys and the mouse choose it by.
        public let id: String
        public let ticket: Core.TicketId
        public let title: String
        public let priority: Core.TicketPriority?
        public let assignee: String?
        public let foot: Foot
    }

    /// Every column, one with nothing in it too.
    public let columns: [Column]
    public let closed: [Card]

    init(_ sections: [MissionControl.Section], _ parts: Core.Parts, now: Date) {
        let rows = sections.flatMap(\.rows)
        let cards = { (place: Core.TicketColumn) in
            rows.filter { $0.stands?.column == place }.compactMap { Card($0, parts, now: now) }
        }
        columns = [.todo, .inProgress, .inReview, .done].map { Column(place: $0, cards: cards($0)) }
        closed = cards(.closed)
    }
}

/// What of an item is its ticket's own, which reading the ticket again could
/// tell more of: not the tab or the PR on it, which come and go here.
public struct TicketItself: Equatable {
    let title: String
    let status: String?
    let priority: Core.TicketPriority?
    let assignee: String?
    let updatedAt: Core.Millis?

    public init(_ item: Core.Item) {
        title = item.title
        let stands = item.stands
        (status, priority, assignee) = (stands?.status, stands?.priority, stands?.assignee)
        updatedAt = stands?.updatedAt
    }
}

extension TicketsBoard.Card {
    fileprivate init?(_ row: MissionControl.Row, _ parts: Core.Parts, now: Date) {
        guard let stands = row.stands, case .whole(.ticket(let ticket))? = row.beside else { return nil }
        (id, self.ticket) = (row.id, ticket)
        title = row.title.hasPrefix("\(ticket) ") ? String(row.title.dropFirst(ticket.count + 1)) : row.title
        (priority, assignee) = (stands.priority, stands.assignee)
        let age = row.time.map { Core.span($0, now: now) }
        let tab = stands.tab.flatMap { parts.tabs[$0] }
        switch stands.column {
        case .closed: foot = .closed(stands.status, age)
        case .done where age != nil: foot = .done(age ?? "")
        default:
            if let tab {
                let group = parts.groups.first { $0.key == tab.group }
                foot = .tab(number: tab.number, words: group?.name ?? "", state: Core.Parts.state(of: tab.group))
            } else if let pr = stands.pr.flatMap({ parts.prs[$0] }) {
                foot = .pr(pr.id.numbered, pr.checksState)
            } else {
                foot = .none
            }
        }
    }
}

extension Core.TicketColumn {
    public var title: String {
        switch self {
        case .todo: "Todo"
        case .inProgress: "In Progress"
        case .inReview: "In Review"
        case .done: "Done"
        case .closed: "Closed This Week"
        }
    }
}

extension Core {
    /// How long since, in its largest unit ("3 days").
    static func span(_ at: Millis, now: Date = .now) -> String {
        let minutes = max(1, Int(now.timeIntervalSince1970 / 60) - Int(at / 60_000))
        let (count, unit) =
            minutes < 60 ? (minutes, "minute") : minutes < 1440 ? (minutes / 60, "hour") : (minutes / 1440, "day")
        return "\(count) \(unit)\(count == 1 ? "" : "s")"
    }
}
