import Foundation

extension Core {
    /// What mission control shows of the core protocol's state, as it stands.
    public struct Parts: Equatable {
        public internal(set) var groups: [Group] = []
        public internal(set) var tabs: [TabId: Tab] = [:]
        public internal(set) var prompts: [PromptId: Prompt] = [:]
        public internal(set) var prs: [PrId: Pr] = [:]
        public internal(set) var tickets: [TicketId: Ticket] = [:]
        public internal(set) var views: [ViewId: View] = [:]
        /// The notifications told, and those a terminal's sidebar lists.
        public internal(set) var notifications: [NotificationId: Notification] = [:]
        public internal(set) var settings: [String: SettingValue] = [:]
        /// Switchboard's own restart, going, failed or just made.
        public internal(set) var restart: Restart?
        /// The views the connection may see, in the order they are listed.
        public internal(set) var listed: [ViewId] = []
        /// Whether the server has said what the views are.
        public private(set) var hasViews = false

        public init() {}

        mutating func hold(_ part: Holds) {
            func byId<T: Identifiable>(_ things: [T]) -> [T.ID: T] {
                Dictionary(things.map { ($0.id, $0) }) { _, last in last }
            }
            switch part {
            case .tabs(let groups, let tabs): (self.groups, self.tabs) = (groups, byId(tabs))
            case .prompts(let prompts): self.prompts = byId(prompts)
            case .prs(let prs): self.prs = byId(prs)
            case .tickets(let tickets): self.tickets = byId(tickets)
            case .views(let views): (self.views, hasViews) = (byId(views), true)
            case .notifications(let notifications): self.notifications = byId(notifications)
            case .settings(let settings):
                self.settings = Dictionary(settings.map { ($0.name, $0.value) }) { _, last in last }
            case .restart(let restart): self.restart = restart
            default: break
            }
        }

        mutating func take(_ change: Change) {
            switch change {
            case .whole(let part): hold(part)
            case .groups(let groups): self.groups = groups
            case .tab(let tab): tabs[tab.id] = tab
            case .tabGone(let tab): tabs[tab] = nil
            case .prompt(let prompt): prompts[prompt.id] = prompt
            case .promptGone(let prompt): prompts[prompt] = nil
            case .pr(let pr): prs[pr.id] = pr
            case .prGone(let pr): prs[pr] = nil
            case .ticket(let ticket): tickets[ticket.id] = ticket
            case .ticketGone(let ticket): tickets[ticket] = nil
            case .view(let view): views[view.id] = view
            case .viewGone(let view): views[view] = nil
            case .notification(let told): notifications[told.id] = told
            case .notificationGone(let told): notifications[told] = nil
            case .setting(let setting): settings[setting.name] = setting.value
            default: break
            }
        }

        /// The views in the order they are listed; one that came since the
        /// connection, a plugin's just added, after them.
        var shown: [View] {
            let known = Set(listed)
            let added = views.values.filter { !known.contains($0.id) }
            return listed.compactMap { views[$0] } + added.sorted { $0.title < $1.title }
        }

        /// The tabs of a group, in its order.
        func tabs(in group: String) -> [Tab] {
            tabs.values.filter { $0.group == group }.sorted { $0.place < $1.place }
        }

        /// The tabs waiting on you, in the order they are listed.
        public var needy: [Tab] { tabs(in: Self.needs) + tabs(in: Self.elsewhere) }

        /// The key of the group of tabs waiting on you.
        static let needs = "needs"

        /// How a group of tabs stands.
        static func state(of group: String) -> ItemState {
            switch group {
            case needs, elsewhere: .needsYou
            case "landing", "queue": .landing
            case "failing": .failed
            case "working": .working
            default: .idle
            }
        }

        /// What a tab's Claude asks, as its screen has it.
        func asks(_ tab: Tab) -> String? {
            prompt(of: tab)?.question
        }
    }
}

extension Core.Pr {
    /// Where it stands in a word or two, by what is yours to do first.
    var status: (words: String, state: Core.ItemState) {
        if state == .merged { return ("Merged", .passed) }
        if state == .closed { return ("Closed", .idle) }
        if inMergeQueue { return ("In the queue", .landing) }
        if review == .changesAsked { return ("Changes asked", .needsYou) }
        if checks.failed > 0 { return ("Failing", .failed) }
        if state == .draft { return ("Draft", .idle) }
        if checks.running > 0 { return ("Checks running", .working) }
        if review == .approved { return ("Approved", .passed) }
        return checks.passed > 0 ? ("Checks passed", .passed) : ("In review", .idle)
    }

    /// How its checks stand, idle with none.
    var checksState: Core.ItemState {
        if checks.failed > 0 { return .failed }
        if checks.running > 0 { return .working }
        return checks.passed > 0 ? .passed : .idle
    }

    /// The facts under its title where it is read whole.
    public var facts: String {
        let names: [Core.PrState: String] = [
            .draft: "Draft", .open: "Open", .merged: "Merged", .closed: "Closed",
        ]
        let reviews: [Core.Review: String] = [
            .needed: "waiting for review", .approved: "approved", .changesAsked: "changes asked",
        ]
        let counted = [(checks.failed, "failed"), (checks.running, "running"), (checks.passed, "passed")]
        let checked = counted.filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: ", ")
        let said = [
            id.numbered, state.flatMap { names[$0] }, inMergeQueue ? "in the merge queue" : nil,
            review.flatMap { reviews[$0] }, checked.isEmpty ? nil : "checks: \(checked)",
        ]
        return said.compactMap { $0 }.joined(separator: " · ")
    }
}

extension Core.PrId {
    /// `PR 41`, of a PR's id.
    var numbered: String { "PR \(split(separator: "#").last ?? "")" }
    /// Its repository, without the owner.
    var repository: String {
        split(separator: "#").first?.split(separator: "/").last.map(String.init) ?? ""
    }
}

extension Core {
    public static func dollars(_ spent: Double) -> String { String(format: "$%.2f", spent) }

    /// When something was or is due, as a list says it: how long ago for
    /// today's past, else its time or its day.
    public static func when(
        _ at: Millis, now: Date = .now, in calendar: Calendar = .current
    ) -> String {
        let date = Date(timeIntervalSince1970: Double(at) / 1000)
        let minutes = Int(now.timeIntervalSince(date) / 60)
        let isToday = calendar.isDate(date, inSameDayAs: now)
        if isToday, minutes >= 0 {
            func counted(_ n: Int, _ unit: String) -> String { "\(n) \(unit)\(n == 1 ? "" : "s")" }
            if minutes < 1 { return "now" }
            return minutes < 60 ? counted(minutes, "minute") : counted(minutes / 60, "hour")
        }
        let time = date.formatted(date: .omitted, time: .shortened)
        if isToday { return time }
        let days = abs(date.timeIntervalSince(now)) / 86400
        let day = days < 6
            ? date.formatted(.dateTime.weekday(.abbreviated))
            : date.formatted(.dateTime.month(.abbreviated).day())
        return date > now ? "\(day) \(time)" : day
    }
}
