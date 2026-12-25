import Foundation

/// Mission control's Slack view as board 264 draws it: its sections, the
/// threads of the chosen one, and the messages of the chosen thread, which the
/// server is asked for.
extension MissionControl {
    public static let slack: Core.ViewId = "slack"

    /// Whether the view in front is Slack's three columns: alone, with
    /// something to list.
    public var showsSlack: Bool {
        front == Self.slack && isAlone && parts.views[Self.slack]?.groups.contains { !$0.items.isEmpty } == true
    }

    /// The threads by section, as the server has them in order, but the
    /// channels before the direct messages, as the column lists them.
    func slackSections() -> [Section] {
        let all = (parts.views[Self.slack]?.groups ?? []).flatMap(\.items)
        let isDirect = { (item: Core.Item) in item.slack?.section.kind == .direct }
        let items = all.filter { !isDirect($0) } + all.filter(isDirect)
        // Off, the messages are listed alone.
        let hasThreads = parts.settings["slack_threads"] != .on(false)
        var sections: [(id: String, title: String, rows: [Row])] = []
        for item in items {
            guard let slack = item.slack else { continue }
            if sections.last?.id != slack.section.id { sections.append((slack.section.id, slack.section.name, [])) }
            sections[sections.count - 1].rows.append(Self.row(of: item, slack, hasThread: hasThreads))
        }
        return sections.map { Section(title: $0.title, state: .idle, rows: $0.rows) }
    }

    private static func row(of item: Core.Item, _ slack: Core.SlackRow, hasThread: Bool) -> Row {
        // What the server's filter reads, so both leave the same rows.
        let words = [item.title, item.detail, item.searchText]
        var row = Row(
            id: item.id, title: slack.by.name, under: [slack.text],
            right: item.time.map { Core.age($0) } ?? "", rightState: nil, state: item.state, number: nil,
            target: .item(view: Self.slack, item: item.id), beside: hasThread ? .whole(.slackThread(item: item.id)) : nil,
            time: item.time, words: words.joined(separator: " ").lowercased())
        row.slack = slack
        return row
    }

    /// The line under its title: what is new, and when it was last looked at.
    func slackLine(_ view: Core.View, now: Date) -> String {
        guard view.standing.type == .loaded else { return view.line }
        let rows = view.groups.flatMap(\.items).compactMap(\.slack)
        let threads = rows.filter { $0.new > 0 && $0.replies > 0 }.count
        let messages = rows.reduce(0) { $0 + $1.new }
        let new =
            switch (threads, messages) {
            case (0, 0): "Nothing new"
            case (0, 1): "1 new message"
            case (0, _): "\(messages) new messages"
            case (1, _): "1 thread with new replies"
            default: "\(threads) threads with new replies"
            }
        return [new, view.readAt.map { "looked \(WorkPage.ago($0, now))" }].compactMap { $0 }
            .joined(separator: " · ")
    }

    // MARK: Moving in it

    /// The row a section opens at, as Slack opens a conversation.
    static func opened(_ rows: [Row]) -> Row? {
        rows.last { $0.slack?.section.id == rows.first?.slack?.section.id }
    }

    /// Where the chosen row is: its section, its place there, and whether it is
    /// the newest, which new ones are followed from.
    struct SlackPlace {
        let row: String
        let section: String
        let at: Int
        let isNewest: Bool
    }

    var slackPlace: SlackPlace? {
        guard let row = chosen(in: Self.slack), let rows = column(by: 0)?.rows,
            let at = rows.firstIndex(where: { $0.id == row.id })
        else { return nil }
        return SlackPlace(
            row: row.id, section: row.slack?.section.id ?? "", at: at, isNewest: at == rows.count - 1)
    }

    /// Stays in the section what was chosen was in, once the rows have changed:
    /// on its newest while that was chosen, else on the same row or what came
    /// in its place. With the section gone, the one now there opens.
    mutating func keepSlack(at was: SlackPlace) {
        let its = sections(of: Self.slack).first { $0.rows.first?.slack?.section.id == was.section }?.rows
        guard let its, let newest = its.last else { return goToSection(0) }
        if was.isNewest { return choose(newest.id, in: Self.slack) }
        let same = its.first { $0.id == was.row }
        choose((same ?? its[min(was.at, its.count - 1)]).id, in: Self.slack)
    }

    /// Opens the section this many on from the chosen one's, staying at the
    /// ends.
    mutating func goToSection(_ by: Int) {
        let all = sections(of: Self.slack)
        guard let now = chosen(in: Self.slack),
            let at = all.firstIndex(where: { $0.rows.contains { $0.id == now.id } }),
            let newest = all[min(max(at + by, 0), all.count - 1)].rows.last
        else { return }
        choose(newest.id, in: Self.slack)
    }

    /// A section pressed with the mouse.
    public mutating func press(slackSection id: String) {
        let its = sections(of: Self.slack).first { $0.rows.first?.slack?.section.id == id }
        guard let newest = its?.rows.last else { return }
        press(newest.id, in: Self.slack)
        focus = .sections
    }

    /// Goes to the pane this many on, staying at the ends.
    mutating func goAcross(_ by: Int) {
        let panes = panesAcross
        guard focus != .views else { return }
        let at = panes.firstIndex(of: focus == .reply ? .beside : focus) ?? panes.firstIndex(of: .list) ?? 0
        focus = panes[min(max(at + by, 0), panes.count - 1)]
    }

    // MARK: What is done in it

    /// Replying to the chosen thread, none while it can't be replied to.
    public var slackReply: Core.Offer? {
        guard showsSlack, let row = chosen(in: Self.slack), row.beside != nil else { return nil }
        let items = parts.views[Self.slack]?.groups.flatMap(\.items) ?? []
        return items.first { $0.id == row.id }?.offers.first { $0.action == "reply" && $0.allowed }
    }

    private func take(_ offer: Core.Offer?) -> Effect? {
        guard let offer, let row = chosen(in: Self.slack) else { return nil }
        return .take(offer, on: row.target)
    }

    /// Opens the reply box.
    public func takeReply() -> Effect? { take(slackReply) }

    /// Plays a video of the chosen thread, or shows a picture of it, whether or
    /// not the row's menu offers to.
    public func play(file: String) -> Effect? {
        showsSlack ? take(Self.showing(file: file)) : nil
    }

    /// What shows a file of a thread, taken on its row of the Slack view.
    public static func showing(file: String) -> Core.Offer {
        let given = Core.Choice(value: file, words: "", detail: "", group: nil)
        return Core.Offer(
            action: "play-media", words: "", allowed: true, whyNot: nil, asks: false, choices: ["file": [given]])
    }
}

extension Core.SlackSection {
    /// As its row and its heading name it.
    public var name: String { kind == .channel ? "# \(title)" : title }
}

extension Core.SlackRow {
    /// What is said beside its sender's name.
    public func facts(now: Date = .now) -> [String] {
        [
            // The other sections are of one conversation each.
            [.mentions, .threads].contains(section.kind) && !place.isEmpty ? place : nil,
            started.map { "started \(Core.age($0, now: now)) ago" },
            answered && replies == 0 ? "↩ replied" : nil,
            section.kind == .reminders ? "due" : nil,
            reaction.map { "\($0.by) reacted \($0.emoji)" },
            markFailed == nil ? nil : "not marked read",
        ].compactMap { $0 }
    }

    /// "4 replies", empty for a message with none.
    public var repliesLine: String { Core.replies(replies) }
}

extension Core.SlackThread {
    /// Where it is, and how many replies it has.
    public var line: String {
        let place = place.hasPrefix("#") ? "# \(place.dropFirst())" : place
        return [place, Core.replies(replies)].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The message what is new starts at.
    public var firstNew: Int? { messages.firstIndex(where: \.new) }
}

extension Core.SlackEvent {
    public func isOver(now: Date = .now) -> Bool {
        ends.map { Double($0) / 1000 <= now.timeIntervalSince1970 } ?? false
    }

    /// When it is: all day, going on, or how soon.
    public func soon(now: Date = .now) -> String {
        guard let starts else { return "Today" }
        let minutes = Int((Double(starts) / 1000 - now.timeIntervalSince1970) / 60)
        if Double(starts) / 1000 <= now.timeIntervalSince1970 { return "Now" }
        return minutes < 60 ? "In \(max(1, minutes))m" : "In \(minutes / 60)h \(minutes % 60)m"
    }
}

extension Core {
    static func replies(_ count: Int) -> String {
        switch count {
        case 0: ""
        case 1: "1 reply"
        default: "\(count) replies"
        }
    }
}
