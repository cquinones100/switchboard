import Foundation

/// Mission control's Notifications view as board 262 draws it: the
/// notifications by source, each source's heading a row the cursor rests on,
/// one that is folded standing for its notifications.
extension MissionControl {
    public static let notifications: Core.ViewId = "notifications"

    /// What a row of the Notifications view is: a notification, or a source's
    /// heading.
    public struct NoticeRow: Equatable {
        /// The source's name, which its symbol goes by.
        public let source: String
        /// What it goes by when it is a kind of its own in its source.
        public let kind: Kind
        /// Set for a heading.
        public let heading: Heading?

        public enum Kind: Equatable { case usual, failing }

        public struct Heading: Equatable {
            /// How many it is over.
            public let count: Int
            public let isFolded: Bool
            /// The newest of them, which a folded one shows.
            public let newest: Newest
        }

        public struct Newest: Equatable {
            public let title: String
            public let kind: Kind
            public let time: Core.Millis?
            /// Why the sidebar no longer shows it, when it doesn't.
            public let says: String
            public let isDimmed: Bool
            /// What its own menu is on.
            public let target: Core.Target
        }
    }

    /// The sources in their order, each its heading, then its notifications
    /// but for a folded one's. A filter's terms are looked for in those too,
    /// a heading then standing for what they find alone.
    func noticeSections(with terms: [Substring]) -> [Section] {
        (parts.views[Self.notifications]?.groups ?? []).compactMap { group in
            let isFolded = group.isFolded && terms.isEmpty
            let rows = group.items.map { noticeRow(of: $0, in: group) }.filter { $0.has(terms) }
            guard let newest = Self.newest(of: rows) else { return nil }
            let heading = group.item.map { id -> Row in
                var row = noticeHeading(id, of: group.title, over: rows.count, newest: newest, isFolded: isFolded)
                row.isPassedOver = !terms.isEmpty
                return row
            }
            return Section(
                title: group.title, state: .idle,
                rows: (heading.map { [$0] } ?? []) + (isFolded ? [] : rows))
        }
    }

    private static func kind(of id: Core.ItemId) -> NoticeRow.Kind {
        // A failing default branch, among the PRs' news.
        id.hasPrefix("prs\tfailing:") ? .failing : .usual
    }

    private func noticeHeading(
        _ id: Core.ItemId, of source: String, over count: Int, newest: Row, isFolded: Bool
    ) -> Row {
        let shown = NoticeRow.Newest(
            title: newest.title, kind: Self.kind(of: newest.id), time: newest.time, says: newest.right,
            isDimmed: newest.isDimmed, target: newest.target)
        let more = count > 1 ? "And \(count - 1) more from \(source)" : ""
        var row = Row(
            id: id, title: source, under: isFolded ? [more.isEmpty ? newest.under.first ?? "" : more] : [],
            right: "", rightState: nil, state: .idle, number: nil,
            target: .item(view: Self.notifications, item: id), beside: newest.beside, words: "")
        row.notice = NoticeRow(
            source: source, kind: .usual,
            heading: .init(count: count, isFolded: isFolded, newest: shown))
        return row
    }

    private func noticeRow(of item: Core.Item, in group: Core.ItemGroup) -> Row {
        let sidebar = item.notice?.sidebar ?? .shown
        // A PR's news is about the PR, as the PRs view reads it.
        // One the server no longer lists has only the notification's words.
        let listed = item.pr.flatMap { parts.prs[$0]?.id }
        let pr = item.id.hasPrefix("prs\t") ? listed.map(Core.Wanted.pr) : nil
        let words = [item.title, item.detail, item.searchText].joined(separator: " ").lowercased()
        var row = Row(
            id: item.id, title: item.title,
            under: [item.detail, item.notice?.ledTo ?? ""].filter { !$0.isEmpty },
            right: sidebar == .shown ? "" : sidebar.rawValue.capitalized, rightState: nil, state: item.state,
            number: nil, target: .item(view: Self.notifications, item: item.id),
            beside: .whole(pr ?? .notice(item: item.id)), part: item.part, isDimmed: sidebar != .shown,
            time: item.time, words: words)
        row.notice = NoticeRow(source: group.title, kind: Self.kind(of: item.id), heading: nil)
        return row
    }

    /// The heading that stands for a notification its source's fold hides.
    func heading(over id: Core.ItemId, among rows: [Row]) -> Row? {
        let group = parts.views[Self.notifications]?.groups.first { $0.items.contains { $0.id == id } }
        return rows.first { $0.id == group?.item }
    }

    /// The event a meeting's notification is about, and its day, while the
    /// calendar has it.
    public func meeting(chosenIn listing: Listing) -> (event: Core.Event, day: Core.CalendarDay)? {
        let row = listing.chosen
        guard front == Self.notifications, let target = row?.shown,
            case .item(_, let item) = target, item.hasPrefix("meeting\tmeeting:")
        else { return nil }
        let its = Core.notification(of: item).dropFirst("meeting\tmeeting:".count)
        for day in calendarDays?.days ?? [] {
            if let event = day.events.first(where: { $0.item == its }) { return (event, day) }
        }
        return nil
    }

    /// The PR's news shown as its PR, whose own buttons are asked for apart.
    public var prsNews: Core.ItemId? {
        guard front == Self.notifications, case .pr = reading, case .item(_, let id) = chosen(in: front)?.shown else {
            return nil
        }
        return id
    }

    /// Whether a thread is a row the Slack view still has, which its pictures
    /// are opened from.
    public func isListed(_ thread: Core.SlackThread) -> Bool {
        parts.views[Self.slack]?.groups.contains { $0.items.contains { $0.id == thread.item } } == true
    }

    /// The newest row, the first listed of equal ones.
    static func newest(of rows: [Row]) -> Row? {
        rows.reduce(nil) { newest, row in
            guard let newest else { return row }
            return (row.time ?? .min) > (newest.time ?? .min) ? row : newest
        }
    }
}

extension Core {
    /// How long ago something was in as few letters as say it ("1m", "3h",
    /// "2d"), or when it is, for one still to come (a meeting).
    public static func age(_ at: Millis, now: Date = .now) -> String {
        let seconds = now.timeIntervalSince1970 - Double(at) / 1000
        if seconds <= -1 { return when(at, now: now) }
        let minutes = Int(seconds) / 60
        if minutes < 1 { return "now" }
        if minutes < 60 { return "\(minutes)m" }
        return minutes < 24 * 60 ? "\(minutes / 60)h" : "\(minutes / (24 * 60))d"
    }
}

extension MissionControl.Row {
    /// What is shown beside it: itself, or the newest a heading stands for.
    public var shown: Core.Target { notice?.heading?.newest.target ?? target }
}

extension Core.WholeNotice {
    /// The line under its place: what its thread holds, and which view shows
    /// it so.
    public var facts: String {
        var facts: [String] = []
        if let thread {
            if thread.replies > 0 {
                let new = thread.messages.filter(\.new).count
                facts.append("Thread · \(Core.replies(thread.replies))\(new > 0 ? ", \(new) new" : "")")
            } else {
                facts.append(why.prefix(1).uppercased() + why.dropFirst())
            }
        }
        if thread != nil, let view { facts.append("as the \(view) view shows it") }
        return facts.joined(separator: " · ")
    }

    /// The offer that opens a link in its words, which knows the browser
    /// profile it opens in (a meeting's call in your calendar's).
    public func offer(opening link: URL) -> Core.Offer? {
        offers.first { $0.action == "open-link" && $0.choices["link"]?.first?.value == link.absoluteString }
    }

    public var buttons: [Core.NoticeButton] { Core.NoticeButton.of(offers, in: view) }
}

extension Core {
    /// A button of the notification shown.
    public struct NoticeButton {
        public let words: String
        public let offer: Offer

        /// Those of a notification offering these: the view it came from, or
        /// what it leads to, first; a suggestion's are its first answers, the
        /// rest being in its menu. `view` is the title of the one that lists
        /// what it is about.
        static func of(_ offers: [Core.Offer], in view: String?) -> [Self] {
            let leads = ["show-in-view", "open-view", "open-autopilot", "open-note", "go-to-tab", "open-link"]
            let goes = leads.lazy.compactMap { action in offers.first { $0.action == action } }.first
            let dismiss = offers.first { $0.action == "dismiss" }
            let answers = offers.filter { $0.action == "answer-suggestion" }.prefix(2)
            if !answers.isEmpty { return answers.map { Self(words: $0.words, offer: $0) } }
            return [
                goes.map { offer in
                    Self(
                        words: offer.action == "show-in-view" ? view.map { "Show in \($0) View" } ?? offer.words : offer.words, offer: offer)
                },
                dismiss.map { Self(words: "Dismiss", offer: $0) },
            ].compactMap { $0 }
        }
    }
}
