import Foundation

extension Core.Parts {
    /// The notifications at the sidebar's bottom from one source, on one line
    /// (board 117).
    public struct NoticeLine: Equatable, Identifiable {
        /// The source, as the Notifications view heads it.
        public let title: String
        public let count: Int
        /// What its newest one says.
        public let words: String
        /// Its newest one, by its id in the Notifications view.
        public let newest: Core.ItemId

        public var id: String { title }
    }

    /// Whether Settings has the sidebar show notifications.
    public var showsNotifications: Bool { settings["sidebar_notifications"] != .on(false) }

    /// A line for each source with a notification the terminal's sidebar
    /// shows, by their newest. The view also keeps two weeks of the ones dealt
    /// with, marked only while their history is kept, so which those are is
    /// the `notifications` part's to say.
    public var noticeLines: [NoticeLine] {
        guard showsNotifications, let view = views["notifications"] else { return [] }
        let lines = view.groups.compactMap { group -> (line: NoticeLine, at: Core.Millis)? in
            var listed = Set<Core.NotificationId>()
            let items = group.items.sorted { ($0.time ?? 0) > ($1.time ?? 0) }.filter { item in
                let id = Self.notification(of: item)
                return notifications[id] != nil && listed.insert(id).inserted
            }
            guard let newest = items.first else { return nil }
            let line = NoticeLine(
                title: group.title, count: items.count, words: Self.words(of: newest), newest: newest.id)
            return (line, newest.time ?? 0)
        }
        return lines.sorted { $0.at > $1.at }.map(\.line)
    }

    /// An item's id is its notification's, with which time it came after it
    /// (src/mission/history.rs's `own_id`).
    private static func notification(of item: Core.Item) -> Core.NotificationId {
        String(item.id.prefix { $0 != "\u{1f}" })
    }

    /// Its words on one line, as the terminal's sidebar has them
    /// (src/sidebar/notices.rs's `words`).
    private static func words(of item: Core.Item) -> String {
        var (title, detail) = (item.title, item.detail)
        switch item.id.prefix(while: { $0 != "\t" }) {
        case "slack":
            // Without the mark it starts with.
            title = title.firstIndex(of: " ").map { String(title[title.index(after: $0)...]) } ?? title
        case "meeting":
            title = title.replacingOccurrences(of: " · ↵ joins", with: "")
        case "inbox":
            // Who did what first, then the ticket.
            (title, detail) = detail.isEmpty ? (title, "") : (detail.components(separatedBy: ": ")[0], title)
        case "new-notes":
            // What wrote it first, which its detail says (src/day/new_notes.rs).
            let written = detail.hasPrefix("Written from ") ? detail.dropFirst("Written ".count) : ""
            (title, detail) = (written.range(of: " into ").map { String(written[..<$0.lowerBound]) } ?? "", title)
        case "prs", "routines": break
        default: detail = ""
        }
        return [title, detail].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}
