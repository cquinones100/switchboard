import Foundation

/// A PR or a ticket as the app's own view of it shows it (boards 251 to 253):
/// the conversation as cards, and the facts beside it as rows, each with an
/// id to be chosen, searched and scrolled to by.
public struct WorkPage: Equatable {
    public enum Tone: Equatable { case plain, dim, good, bad, wait, merged }

    public struct Chip: Equatable {
        public let words: String
        public let tone: Tone
    }

    public struct Reply: Equatable {
        public let id: String?
        public let name: String
        public let said: String
        public let isBot: Bool
        public let text: String
    }

    public struct Card: Equatable, Identifiable {
        public let id: String
        public let name: String
        /// What they did and when ("commented 1 hour ago").
        public let said: String
        public let isAuthor: Bool
        public let isBot: Bool
        public let code: String?
        public let text: String
        /// How many replies there are before the ones given.
        public let earlier: Int
        public let replies: [Reply]
        public let url: String?

        /// All of it, for the clipboard.
        public var whole: String {
            ([text] + replies.map { "\($0.name): \($0.text)" }).joined(separator: "\n\n")
        }
    }

    public struct Row: Equatable, Identifiable {
        public enum End: Equatable {
            case none
            case words(String, Tone)
            case lines(added: Int, removed: Int)
        }
        public enum Lead: Equatable {
            case none
            case mark(String, Tone)
            case face
            /// What the words are, in a column of its own ("Priority").
            case name(String)
        }

        public let id: String
        public let lead: Lead
        public let words: String
        public let tone: Tone
        public let end: End
        public let url: String?
    }

    public struct Part: Equatable, Identifiable {
        /// Small words over some of its rows ("Required"), empty for none.
        public struct Rows: Equatable {
            public let title: String
            public let rows: [Row]
        }

        public var id: String { title }
        public let title: String
        public let count: String
        public let groups: [Rows]
        /// What it leaves out ("and 12 more").
        public let more: String?
    }

    /// What it is, in the bar: "PR 212".
    public let name: String
    public let title: String
    /// Under the title, `**` around what stands out.
    public internal(set) var line: String
    /// Its lines added and removed.
    public internal(set) var lines: (added: Int, removed: Int)?
    public internal(set) var chips: [Chip]
    public internal(set) var why: String
    /// Its description, where that is no card of its own.
    public internal(set) var text: String?
    public internal(set) var cards: [Card]
    /// Under the cards, what isn't shown of them.
    public let left: String?
    /// Under the conversation, and beside it.
    public let under: [Part]
    public internal(set) var facts: [Part]
    public let url: String?
    public let read: Core.Read
    /// The comment, or the reply, marked new.
    public internal(set) var new: String?

    public static func == (a: WorkPage, b: WorkPage) -> Bool {
        a.name == b.name && a.title == b.title && a.line == b.line && a.chips == b.chips
            && a.why == b.why && a.text == b.text && a.cards == b.cards && a.left == b.left && a.under == b.under
            && a.facts == b.facts && a.url == b.url && a.read == b.read && a.new == b.new
            && a.lines?.added == b.lines?.added && a.lines?.removed == b.lines?.removed
    }

    /// What Tab stops at, in the order it is read: each card, then each row
    /// that opens something.
    public var stops: [String] {
        cards.map(\.id) + rows.filter { $0.url != nil }.map(\.id)
    }

    public var rows: [Row] { (under + facts).flatMap { $0.groups.flatMap(\.rows) } }

    /// Each place a search finds words in, in the order it is read: a block
    /// of a card's Markdown, or a row.
    var places: [(id: String, words: String)] {
        let texts = cards.flatMap { card in
            [(card.id, card.text)] + card.replies.enumerated().map { ("\(card.id)/\($0)", $1.text) }
        }
        let blocks = texts.flatMap { id, text in
            MarkdownBlock.parse(text).enumerated().map { (Self.block(id, $0), $1.words) }
        }
        return [(Self.top, title)] + blocks + rows.map { ($0.id, $0.words) }
    }

    /// The Mermaid diagrams its texts have, by their source, and the
    /// pictures, by their link.
    public var pictures: (diagrams: [String], links: [String]) {
        let texts = cards.flatMap { [$0.text] + $0.replies.map(\.text) }
        var (diagrams, links): ([String], [String]) = ([], [])
        for block in texts.flatMap(MarkdownBlock.parse) {
            switch block {
            case .code("mermaid", let source): diagrams.append(source)
            case .picture(let link, _): links.append(link)
            default: break
            }
        }
        return (diagrams, links)
    }

    /// What stands where the conversation would, with none of it read yet.
    public var missing: String? {
        if text != nil || !cards.isEmpty { return nil }
        return read.reading ? "Reading…" : read.failed ?? "No description"
    }

    /// The title's place, and a block's of a text.
    public static let top = "top"
    public static func block(_ text: String, _ at: Int) -> String { "\(text)#\(at)" }

    /// The description's place.
    public static let description = "description"

    static func ago(_ at: Core.Millis?, _ now: Date) -> String {
        guard let at else { return "" }
        let then = Date(timeIntervalSince1970: Double(at) / 1000)
        if now.timeIntervalSince(then) < 60 { return "just now" }
        let how = RelativeDateTimeFormatter()
        how.locale = Locale(identifier: "en_US")
        how.dateTimeStyle = .named
        return how.localizedString(for: then, relativeTo: now)
    }

    /// When it was read, or how that goes.
    public func readLine(_ now: Date) -> String {
        if read.reading { return "Reading…" }
        if read.failed != nil { return "Couldn't be read again" }
        return read.at == nil ? "" : "Read \(Self.ago(read.at, now))"
    }
}

private func person(_ who: Core.Person) -> String { who.name ?? "someone" }

private func after(_ words: String, _ when: String) -> String {
    when.isEmpty ? words : "\(words) \(when)"
}

private func part(_ title: String, _ count: String, _ rows: [WorkPage.Row], more: String? = nil)
    -> WorkPage.Part?
{
    rows.isEmpty
        ? nil : WorkPage.Part(title: title, count: count, groups: [.init(title: "", rows: rows)], more: more)
}

extension WorkPage {
    private static func card(_ comment: Core.Comment, _ now: Date) -> Card {
        let when = ago(comment.at, now)
        let said =
            comment.place.map { place in
                let at = place.path + (place.line.map { ", line \($0)" } ?? "")
                return when.isEmpty ? "on \(at)" : "on \(at) · \(when)"
            } ?? after("commented", when)
        return Card(
            id: comment.id, name: person(comment.by), said: said, isAuthor: comment.byAuthor,
            isBot: comment.by.isBot,
            code: comment.place?.code, text: comment.text,
            earlier: max(0, comment.repliesInAll - comment.replies.count),
            replies: comment.replies.map {
                Reply(
                    id: $0.id,
                    name: person($0.by), said: after("replied", ago($0.at, now)), isBot: $0.by.isBot, text: $0.text)
            }, url: comment.url)
    }

    private static func opening(
        by: Core.Person?, _ at: Core.Millis?, _ text: String?, _ url: String?, _ now: Date
    ) -> [Card] {
        let text = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard by != nil || !text.isEmpty else { return [] }
        return [
            Card(
                id: description, name: by.map(person) ?? "Description",
                said: by == nil ? "" : after("opened this", ago(at, now)), isAuthor: by != nil,
                isBot: by?.isBot == true,
                code: nil, text: text.isEmpty ? "*No description*" : text, earlier: 0, replies: [], url: url)
        ]
    }

    static func row(
        _ id: String, _ lead: Row.Lead, _ words: String, tone: Tone = .plain,
        end: Row.End = .none, url: String? = nil
    ) -> Row { Row(id: id, lead: lead, words: words, tone: tone, end: end, url: url) }

    private static func mark(_ state: Core.TicketState?) -> Row.Lead {
        switch state {
        case .done: .mark("✓", .good)
        case .working: .mark("●", .wait)
        case .dropped: .mark("✗", .dim)
        case .open, nil: .mark("○", .dim)
        }
    }

    private static func mark(_ state: Core.PrState?) -> Row.Lead {
        switch state {
        case .merged: .mark("✓", .merged)
        case .open: .mark("●", .good)
        case .closed: .mark("✗", .bad)
        case .draft, nil: .mark("○", .dim)
        }
    }

    // MARK: A PR

    public init(_ whole: Core.WholePr, now: Date) {
        let (pr, about) = (whole.pr, whole.about)
        name = pr.id.split(separator: "#").last.map { "PR \($0)" } ?? "PR"
        title = pr.title
        (url, read) = (pr.url.isEmpty ? nil : pr.url, pr.read)
        if let about {
            let commits = "\(about.commits) commit\(about.commits == 1 ? "" : "s")"
            let did = pr.state == .merged ? "merged" : pr.state == .closed ? "wanted to merge" : "wants to merge"
            line = "**\(person(about.by))** \(did) \(commits) into **\(about.base)** from **\(about.head)**"
            lines = (about.added, about.removed)
        } else {
            (line, lines) = ("", nil)
        }
        var chips: [Chip] = []
        switch pr.state {
        case .open: chips.append(Chip(words: "Open", tone: .good))
        case .draft: chips.append(Chip(words: "Draft", tone: .dim))
        case .merged: chips.append(Chip(words: "Merged", tone: .merged))
        case .closed: chips.append(Chip(words: "Closed", tone: .bad))
        case nil: break
        }
        if let merge = about?.merge {
            let tone: Tone =
                switch merge.state {
                case .ready: .good
                case .blocked: .bad
                case .behind, .queued: .wait
                case .waiting: .dim
                }
            chips.append(Chip(words: merge.line, tone: tone))
        }
        self.chips = chips
        why = about?.merge?.reasons.joined(separator: ", ") ?? pr.line
        cards =
            Self.opening(by: about?.by, about?.opened, whole.text, url, now)
            + ((about?.comments ?? []) + (about?.threads ?? [])).map { Self.card($0, now) }
        left = about.flatMap {
            $0.threadsLeft == 0
                ? nil : "\($0.threadsLeft) more open review thread\($0.threadsLeft == 1 ? "" : "s") on GitHub"
        }
        under = []
        facts = [Self.checks(whole.checks, inAll: about?.checks), about.flatMap(Self.reviewers), about.flatMap(Self.files)]
            .compactMap { $0 }
    }

    private static func checks(_ checks: [Core.Check], inAll: Core.CheckCounts?) -> Part? {
        if checks.isEmpty { return nil }
        // With none required, there is nothing for the rest to be told from.
        let optional = checks.contains { $0.required == true } ? "Optional" : ""
        let rows = { (title: String, required: Bool?) -> Part.Rows? in
            let its = checks.enumerated().filter { $1.required == required }.map { at, check in
                let mark: Row.Lead =
                    switch check.state {
                    case .failed: .mark("✗", .bad)
                    case .running: .mark("●", .wait)
                    case .passed: .mark("✓", .good)
                    }
                return row("check-\(at)", mark, check.name)
            }
            return its.isEmpty ? nil : Part.Rows(title: title, rows: its)
        }
        let count = { (state: Core.CheckState) in checks.filter { $0.state == state }.count }
        let passed = inAll?.passed ?? count(.passed)
        let all = inAll.map { $0.passed + $0.failed + $0.running } ?? checks.count
        let (left, failing) = (all - checks.count, (inAll?.failed ?? 0) - count(.failed))
        return Part(
            title: "Checks", count: "\(passed) of \(all)",
            groups: [rows("Required", true), rows(optional, false), rows("", nil)].compactMap { $0 },
            more: left > 0 ? "\(left) more" + (failing > 0 ? ", \(failing) failing" : "") : nil)
    }

    private static func reviewers(_ about: Core.PrAbout) -> Part? {
        part("Reviewers", "", about.reviewers.enumerated().map { at, one in
            let said: (String, Tone) =
                switch one.said {
                case .requested: ("requested", .wait)
                case .requestedAgain: ("requested again", .wait)
                case .approved: ("approved", .good)
                case .changesAsked: ("changes asked", .bad)
                case .commented: ("commented", .dim)
                case .dismissed: ("dismissed", .dim)
                }
            return row("reviewer-\(at)", .face, one.name, end: .words(said.0, said.1))
        })
    }

    private static func files(_ about: Core.PrAbout) -> Part? {
        let left = about.filesInAll - about.files.count
        return part(
            "Files", "\(about.filesInAll)",
            about.files.enumerated().map { at, file in
                row("file-\(at)", .none, file.path, end: .lines(added: file.added, removed: file.removed))
            }, more: left > 0 ? "and \(left) more" : nil)
    }

    // MARK: A ticket

    public init(_ whole: Core.WholeTicket, now: Date) {
        let (ticket, about) = (whole.ticket, whole.about)
        name = ticket.id
        title = ticket.title
        (url, read) = (ticket.url, ticket.read)
        (lines, chips, why, left) = (nil, [], "", nil)
        line =
            about.map { "\(ticket.id) · " + after("opened by **\(person($0.by))**", Self.ago($0.opened, now)) }
            ?? ticket.id
        cards =
            Self.opening(by: about?.by, about?.opened, whole.text, ticket.url, now)
            + (about?.comments ?? []).map { Self.card($0, now) }
        let others = { (kind: String, tickets: [(String, Core.OtherTicket)]) in
            tickets.enumerated().map { at, one in
                Self.row(
                    "\(kind)-\(at)", Self.mark(one.1.state),
                    [one.0, one.1.name, one.1.title].filter { !$0.isEmpty }.joined(separator: " "),
                    url: one.1.url)
            }
        }
        let subs = about?.subIssues ?? []
        let done = subs.filter { $0.state == .done }.count
        under = [part("Sub-issues", "\(done) of \(subs.count) done", others("sub", subs.map { ("", $0) }))]
            .compactMap { $0 }
        let tone: Tone =
            switch ticket.state {
            case .done: .good
            case .working: .wait
            default: .plain
            }
        var fields = [Self.row("status", .name("Status"), ticket.line, tone: tone)]
        let field = { (id: String, name: String, words: String?, url: String?) in
            guard let words, !words.isEmpty else { return }
            fields.append(Self.row(id, .name(name), words, url: url))
        }
        if let about {
            if let priority = about.priority, !priority.isEmpty {
                fields.append(
                    Self.row("priority", .name("Priority"), priority, tone: priority == "Urgent" ? .bad : .plain))
            }
            let assignees = about.assignees
            field("assignee", assignees.count > 1 ? "Assignees" : "Assignee", assignees.joined(separator: ", "), nil)
            field("project", "Project", about.project, nil)
            field("cycle", "Cycle", about.cycle, nil)
            field("milestone", "Milestone", about.milestone, nil)
            field("estimate", "Estimate", about.estimate, nil)
            field("labels", "Labels", about.labels.joined(separator: " · "), nil)
            field("parent", "Parent", about.parent.map { "\($0.name) \($0.title)" }, about.parent?.url)
        }
        let related = (about?.related ?? []).map { one in
            (one.how == .related ? "" : one.how.rawValue, one.ticket)
        }
        let prs = (about?.prs ?? []).enumerated().map { at, pr in
            Self.row("pr-\(at)", Self.mark(pr.state), "\(pr.number) \(pr.title)", url: pr.url)
        }
        let links = (about?.links ?? []).enumerated().map { at, link in
            Self.row("link-\(at)", .none, link.title, url: link.url)
        }
        facts = [
            Part(title: "", count: "", groups: [.init(title: "", rows: fields)], more: nil),
            part("Pull requests", "\(prs.count)", prs),
            part("Related", "\(related.count)", others("related", related)),
            part("Links", "", links),
        ].compactMap { $0 }
    }
}
