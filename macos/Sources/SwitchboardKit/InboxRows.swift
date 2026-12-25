import Foundation

/// Mission control's Inbox as board 263 draws it: Linear's notifications as
/// Mail lists messages, by day, and what the chosen one adds to its ticket.
extension MissionControl {
    public static let inbox: Core.ViewId = "inbox"
    /// Under the notifications, what isn't among them.
    public static let inboxFoot = "Archived and snoozed ones stay in Linear."

    /// What a row of the Inbox tells of its ticket.
    public struct InboxRow: Equatable {
        public let news: Core.News
        let at: Core.Millis?
        /// The tab its ticket is open in, that tab's key, and its group.
        let tab: Core.Tab?
        let key: String
        let group: String

        /// What happened, in a line.
        public var happened: String {
            switch (news.did, news.said) {
            case (.assigned, _): "Assigned it to you"
            case (.commented, let said): said ?? "Commented"
            case (.mentioned, let said?): "You were mentioned: \(said)"
            case (.mentioned, nil): "You were mentioned"
            }
        }
    }

    func inboxSections() -> [Section] {
        (parts.views[Self.inbox]?.groups ?? []).map { day in
            Section(title: day.title, state: .idle, rows: day.items.map(inboxRow))
        }
    }

    private func inboxRow(_ item: Core.Item) -> Row {
        let tab = tab(of: item)
        let inbox = item.news.map { news in
            InboxRow(
                news: news, at: item.time, tab: tab, key: tab.map(Self.key) ?? "",
                group: tab.flatMap { tab in parts.groups.first { $0.key == tab.group }?.name } ?? "")
        }
        var row = Row(
            id: item.id, title: item.title, under: [inbox?.happened ?? item.detail].filter { !$0.isEmpty },
            right: item.time.map { Core.age($0) } ?? "", rightState: nil, state: item.state, number: nil,
            target: .item(view: Self.inbox, item: item.id), beside: item.ticket.map { .whole(.ticket($0)) },
            words: [item.title, item.detail, item.searchText].joined(separator: " ").lowercased())
        row.inbox = inbox
        return row
    }

    /// The tab an item's menu goes to.
    func tab(of item: Core.Item) -> Core.Tab? {
        let goes = item.offers.first { $0.action == "go-to-tab" }?.choices["tab"]?.first
        return goes.flatMap { Int($0.value) }.flatMap { parts.tabs[$0] }
    }

    static func key(of tab: Core.Tab) -> String { tab.number < 10 ? "M-\(tab.number)" : "Tab \(tab.number)" }
}

extension Core {
    /// How long ago something was, as short as it is said ("5m", "3h", "1d").
    public static func age(_ at: Millis, now: Date = .now) -> String {
        let minutes = max(0, Int(now.timeIntervalSince1970 - Double(at) / 1000) / 60)
        if minutes < 1 { return "now" }
        if minutes < 60 { return "\(minutes)m" }
        return minutes < 24 * 60 ? "\(minutes / 60)h" : "\(minutes / (24 * 60))d"
    }
}

extension Core.WholeTicket {
    /// Whether this comment isn't among those it was read with, as one past
    /// the first hundred isn't.
    public func lacks(_ comment: String) -> Bool {
        let comments = about?.comments ?? []
        return !comments.contains { $0.id == comment || $0.replies.contains { $0.id == comment } }
    }

    /// Whether it hasn't been read, its last read failed, or it was read
    /// before the comment this notification is about.
    public func isBehind(_ row: MissionControl.InboxRow?) -> Bool {
        if ticket.read.failed != nil || about == nil { return true }
        guard let row, let comment = row.news.comment, lacks(comment) else { return false }
        guard let read = ticket.read.at, let at = row.at else { return true }
        return read < at
    }
}

extension WorkPage {
    /// The row of the tab on the ticket, which has no address of its own.
    public static let tab = "tab"

    /// A ticket as a notification of the Inbox has it: its comment marked new,
    /// and what your own work has of it among its facts.
    public init(_ whole: Core.WholeTicket, for row: MissionControl.InboxRow, now: Date) {
        self.init(whole, now: now)
        new = row.news.comment
        if let tab = row.tab {
            let lead: Row.Lead = tab.group == Core.Parts.needs ? .mark("●", .wait) : .mark("●", .dim)
            var rows = [Self.row(Self.tab, lead, tab.name)]
            if !row.group.isEmpty { rows.append(Self.row("tab-group", .mark("", .dim), row.group, tone: .dim)) }
            facts.insert(
                Part(title: "Tab", count: row.key, groups: [.init(title: "", rows: rows)], more: nil), at: 1)
        }
        guard let landed = row.news.landed else { return }
        var rows = [
            Self.row("landed", .mark("✓", .good), "Landed \(Self.ago(landed.at, now))"),
            Self.row("landed-subject", .mark("", .dim), "\(landed.hash) \(landed.subject)", tone: .dim),
        ]
        if let file = landed.files.first {
            let name = file.split(separator: "/").last.map(String.init) ?? file
            let more = landed.files.count > 1 ? " +\(landed.files.count - 1)" : ""
            rows.append(Self.row("landed-files", .mark("", .dim), "Touches \(name)\(more)", tone: .dim))
        }
        facts.append(
            Part(title: "From your work", count: "", groups: [.init(title: "", rows: rows)], more: nil))
    }
}
