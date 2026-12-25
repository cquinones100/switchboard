import Foundation

/// The PRs view as the app draws it (board 270): your PRs in columns by where
/// they stand, and under them the ones merged this week.
public struct PrsBoard: Equatable {
    public struct Column: Equatable {
        public let place: Core.PrColumn
        public let cards: [Card]
    }

    public struct Card: Equatable, Identifiable {
        /// The row's, which the keys and the mouse choose it by.
        public let id: String
        /// "PR 41".
        public let name: String
        public let title: String
        /// How its checks stand, none where none are known.
        public let checks: Core.CheckState?
        /// Its repository, its place in its merge queue, or when it merged and
        /// by whom.
        public let about: String
        /// The tab it is open in, else who reviews it, and how that tab stands.
        public let foot: String?
        public let footState: Core.ItemState?
    }

    /// Every column, one with nothing in it too.
    public let columns: [Column]
    public let merged: [Card]

    init(_ sections: [MissionControl.Section], _ parts: Core.Parts, now: Date, in calendar: Calendar) {
        let rows = sections.flatMap(\.rows)
        let cards = { (place: Core.PrColumn) in
            rows.filter { $0.board?.column == place }.compactMap { Card($0, parts, now: now, in: calendar) }
        }
        columns = [.draft, .inReview, .changesAsked, .approved, .landing].map { Column(place: $0, cards: cards($0)) }
        merged = cards(.merged)
    }
}

extension PrsBoard.Card {
    fileprivate init?(_ row: MissionControl.Row, _ parts: Core.Parts, now: Date, in calendar: Calendar) {
        guard let board = row.board, case .whole(.pr(let pr)) = row.beside else { return nil }
        (id, name, title) = (row.id, pr.numbered, row.title)
        checks = parts.prs[pr]?.checks.state
        let tab = parts.tab(on: pr)
        switch board.column {
        case .merged:
            let day = row.time.map { Self.daysAgo(Core.date($0), now, calendar) }
            let by = board.mergedBy.map { "by \($0.you ? "you" : $0.name)" }
            about = [day, by].compactMap { $0 }.joined(separator: ", ")
            (foot, footState) = (nil, nil)
        case .landing:
            // On one line, its tab by its key alone.
            let place = board.landing.map { $0.prefix(1).uppercased() + $0.dropFirst() }
            about = [place ?? pr.repository, tab?.key].compactMap { $0 }.joined(separator: " · ")
            (foot, footState) = (nil, nil)
        case .draft, .inReview, .changesAsked, .approved:
            about = pr.repository
            if let tab {
                let group = parts.groups.first { $0.key == tab.group }
                foot = [tab.key, group?.name].compactMap { $0 }.joined(separator: " ")
                footState = Core.Parts.state(of: tab.group)
            } else {
                footState = nil
                if board.column == .approved, !board.approvedBy.isEmpty {
                    foot = "By \(board.approvedBy.joined(separator: ", "))"
                } else if board.column != .approved, !board.asked.isEmpty {
                    foot = "\(board.asked.joined(separator: ", ")) to review"
                } else {
                    foot = "No tab"
                }
            }
        }
    }

    private static func daysAgo(_ date: Date, _ now: Date, _ calendar: Calendar) -> String {
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0
        return days < 1 ? "Today" : "\(days) day\(days == 1 ? "" : "s") ago"
    }
}

extension MissionControl {
    /// A view's listing as the PRs' board: none for another view, for one of
    /// several, and with no PR to show.
    public func prsBoard(of view: Core.ViewId, _ listing: Listing) -> PrsBoard? {
        guard view == Self.prs, isAlone, !listing.sections.isEmpty else { return nil }
        return PrsBoard(listing.sections, parts, now: now, in: calendar)
    }

    /// The chosen PR's page beside the board, or beside a notification of it,
    /// which may be of one the board no longer has.
    public func prPage(_ whole: Core.WholePr, chosenIn listing: Listing) -> WorkPage? {
        let isNews = listing.chosen?.notice != nil
        let onBoard = isNews ? parts.views[Self.prs]?.groups.flatMap(\.items).first { $0.pr == whole.pr.id } : nil
        guard let board = listing.chosen?.board ?? onBoard?.board else {
            return isNews ? WorkPage(whole, now: now) : nil
        }
        return WorkPage(whole, on: board, tab: parts.tab(on: whole.pr.id), now: now)
    }
}

extension WorkPage {
    /// A PR beside the board: where it stands there and how its checks do,
    /// its description, what was said of it and each check.
    init(_ whole: Core.WholePr, on board: Core.BoardPr, tab: Core.Tab?, now: Date) {
        self.init(whole, now: now)
        let id = whole.pr.id
        line = [id.numbered, id.repository, tab.map { "tab \($0.number)" }].compactMap { $0 }.joined(separator: " · ")
        (lines, why) = (nil, "")
        chips = [Chip(words: board.column.words, tone: board.column.tone)]
        if let checks = whole.about?.checks, let state = checks.state {
            let (count, words, tone): (Int, String, Tone) =
                switch state {
                case .failed: (checks.failed, "failed", .bad)
                case .running: (checks.running, "running", .wait)
                case .passed: (checks.passed, "passed", .good)
                }
            let of = count == checks.total ? "" : " of \(checks.total)"
            chips.append(Chip(words: "\(count)\(of) check\(checks.total == 1 ? "" : "s") \(words)", tone: tone))
        }
        let written = whole.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !written.isEmpty { text = written }
        cards.removeAll { $0.id == Self.description }
        if whole.about != nil, written.isEmpty { text = "*No description*" }
        facts = [Self.checks(byState: whole)].compactMap { $0 } + facts.filter { $0.title != "Checks" }
    }

    /// Its checks, those that failed first, each with how long it ran.
    private static func checks(byState whole: Core.WholePr) -> Part? {
        if whole.checks.isEmpty { return nil }
        let marks: [(Core.CheckState, Row.Lead)] = [
            (.failed, .mark("✗", .bad)), (.running, .mark("●", .wait)), (.passed, .mark("✓", .good)),
        ]
        let rows = marks.flatMap { state, mark in
            whole.checks.filter { $0.state == state }.map { (mark, $0) }
        }.enumerated().map { at, one in
            row("check-\(at)", one.0, one.1.name, end: one.1.took.map { .words(Core.took($0), .dim) } ?? .none)
        }
        let count = { (state: Core.CheckState) in whole.checks.filter { $0.state == state }.count }
        let all = whole.about?.checks
            ?? Core.CheckCounts(passed: count(.passed), failed: count(.failed), running: count(.running))
        let left = all.total - rows.count
        return Part(
            title: "Checks", count: all.words, groups: [.init(title: "", rows: rows)],
            more: left > 0 ? "and \(left) more" : nil)
    }
}

extension Core.PrColumn {
    /// Over its column.
    public var title: String {
        switch self {
        case .draft: "Draft"
        case .inReview: "In Review"
        case .changesAsked: "Changes Asked"
        case .approved: "Approved"
        case .landing: "Landing"
        case .merged: "Merged This Week"
        }
    }

    /// Said of one PR.
    fileprivate var words: String {
        switch self {
        case .inReview: "In review"
        case .changesAsked: "Changes asked"
        case .merged: "Merged"
        case .draft, .approved, .landing: title
        }
    }

    fileprivate var tone: WorkPage.Tone {
        switch self {
        case .draft: .dim
        case .inReview: .plain
        case .changesAsked: .bad
        case .approved: .good
        case .landing, .merged: .merged
        }
    }

    /// How its heading is told in a list.
    var state: Core.ItemState {
        switch self {
        case .draft, .merged: .idle
        case .inReview: .working
        case .changesAsked: .failed
        case .approved: .passed
        case .landing: .landing
        }
    }
}

extension Core.CheckCounts {
    /// How they stand together, none with none of them.
    var state: Core.CheckState? {
        failed > 0 ? .failed : running > 0 ? .running : passed > 0 ? .passed : nil
    }
}

extension Core.Tab {
    /// What goes to it, as the app writes its keys, or its number past the
    /// ninth.
    var key: String { number < 10 ? "M-\(number)" : "Tab \(number)" }
}

extension Core.Parts {
    /// The first tab a PR is open in.
    func tab(on pr: Core.PrId) -> Core.Tab? {
        tabs.values.filter { $0.pr?.lowercased() == pr.lowercased() }.min { $0.number < $1.number }
    }
}
