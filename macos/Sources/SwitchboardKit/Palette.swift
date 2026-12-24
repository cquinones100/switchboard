import AppKit

/// The app's palette (board 246): every action the core protocol lets the app
/// run on something of where it was opened, and every command of the server's
/// and of the app in front's that is no such action yet, each once, by what it
/// does, its group and the key that runs it now.
public struct Palette {
    /// Where it was opened, which its actions act on.
    public struct Place: Equatable {
        public let tab: Core.TabId?
        public let pane: Core.PaneId?
        private(set) var pr: Core.PrId?
        private(set) var ticket: Core.TicketId?
        private(set) var note: Core.NoteId?
        /// What the tab's reminder is for, which a new one starts with.
        private(set) var remindedOf: String?

        public init(tab: Core.TabId?, pane: Core.PaneId?, holding: Core.Tab?) {
            (self.tab, self.pane) = (tab, pane)
            holding.map { hold($0) }
        }

        /// The tab as it is now, which may be known only since.
        mutating func hold(_ tab: Core.Tab) {
            (pr, ticket, note) = (tab.pr, tab.ticket, tab.note)
            remindedOf = tab.reminder?.note
        }

        /// The things there, one of a kind at most.
        public var targets: [Core.Target] {
            [
                .nothing, tab.map(Core.Target.tab), pane.map(Core.Target.pane),
                pr.map(Core.Target.pr), ticket.map(Core.Target.ticket),
                note.map(Core.Target.note),
            ].compactMap { $0 }
        }
    }

    public struct Row: Equatable, Identifiable {
        public enum Does: Hashable {
            case action(String, on: Core.Target)
            /// A command of the app in front, by what `run-in-app` takes for
            /// it and its name.
            case inApp(String, pane: Core.PaneId, command: String)
            /// A command run over the native connection, by its name.
            case command(String)
        }

        public let does: Does
        /// The server's command it is or stands for, by its name.
        public let command: String?
        public let words: String
        public let detail: String
        public let tags: [String]
        /// In the Mac's marks; empty with none.
        public let key: String
        /// Why it isn't allowed there.
        public let whyNot: String?
        /// Whether it asks for more in a form.
        public let needsMore: Bool

        public var id: Does { does }
        public var title: String { needsMore ? "\(words)…" : words }
        /// Its first tag.
        public var group: String { CommandMenus.title(of: tags.first ?? "") }
        /// What the palette says under its rows for the one chosen.
        public var about: String { whyNot ?? detail }
    }

    /// What `run-in-app` is and needs (crates/protocol, `names::RUN_IN_APP`).
    public static let runInApp = "run-in-app"
    public static let commandNeed = "command"
    static let remind = "remind"

    public private(set) var place: Place
    /// In the server's order: the front app's, then the rest, and the ones not
    /// allowed there last.
    public private(set) var rows: [Row] = []
    private var actions: [Core.Action] = []
    private var offers: [Core.Target: [Core.Offer]] = [:]

    public init(at place: Place) { self.place = place }

    public mutating func hold(_ tab: Core.Tab) { place.hold(tab) }

    public mutating func update(
        commands: [Command], keys: KeyTable?, actions: [Core.Action], allowed: [String],
        offers: [Core.Target: [Core.Offer]]
    ) {
        let mine = Set(allowed)
        self.actions = actions.filter { mine.contains($0.name) }
        self.offers = offers
        let targets = Dictionary(place.targets.map { ($0.kind, $0) }) { first, _ in first }
        var left: [Row] = self.actions.compactMap { action in
            guard action.name != Self.runInApp, let on = targets[action.on] else { return nil }
            let offer = offer(action.name, on: on)
            // The server knows of no such thing to do there.
            if offers[on] != nil, offer == nil { return nil }
            // The view in front of the same thing does it itself, and shows
            // it done: the PR view's `pr-view-read-again`.
            let ofTheView = "\(action.on.rawValue)-view-\(action.name)"
            if commands.contains(where: { $0.name == ofTheView && !$0.hidden }) { return nil }
            let by = commands.first { $0.actions.contains(action.name) && !$0.hidden }
            let isKeys = by?.actions.count == 1 || offer?.allowed == true
            return Row(
                does: .action(action.name, on: on), command: by?.name, words: offer?.words ?? action.words,
                detail: action.detail.isEmpty ? by?.detail ?? "" : action.detail,
                tags: action.tags + (by?.tags ?? []).filter { !action.tags.contains($0) },
                key: isKeys ? by?.pressed(keys) ?? "" : "",
                whyNot: offer?.allowed == false ? offer?.whyNot ?? "It can't be done now." : nil,
                needsMore: !action.needs.isEmpty)
        }
        var rows: [Row] = []
        for command in commands {
            let isIts = { (row: Row) in
                if case .action(let name, _) = row.does { command.actions.contains(name) } else { false }
            }
            let its = left.filter(isIts)
            left.removeAll(where: isIts)
            rows += its
            // Listed as the action before it too, by another command's key.
            let isListed = rows.contains(where: isIts)
            if isListed || command.hidden { continue }
            rows.append(row(of: command, keys))
        }
        rows += left
        self.rows = rows.filter { $0.whyNot == nil } + rows.filter { $0.whyNot != nil }
    }

    private func row(of command: Command, _ keys: KeyTable?) -> Row {
        let does: Row.Does =
            if let value = command.inApp, let pane = place.pane {
                .inApp(value, pane: pane, command: command.name)
            } else {
                .command(command.name)
            }
        return Row(
            does: does, command: command.name, words: command.words, detail: command.detail, tags: command.tags,
            key: command.pressed(keys), whyNot: nil, needsMore: false)
    }

    private func offer(_ action: String, on: Core.Target) -> Core.Offer? {
        offers[on]?.first { $0.action == action }
    }

    /// Whether the server has said what can be done to what a row acts on.
    public func isKnown(_ row: Row) -> Bool {
        if case .action(_, let on) = row.does { offers[on] != nil } else { true }
    }

    /// The form for what a row's action needs; `nil` when it needs nothing.
    public func form(for row: Row) -> ActionForm? {
        guard case .action(let name, let on) = row.does,
            let action = actions.first(where: { $0.name == name && $0.on == on.kind }),
            !action.needs.isEmpty
        else { return nil }
        var form = ActionForm(action, on: on, choices: offer(name, on: on)?.choices ?? [:])
        if name == Self.remind, let words = place.remindedOf {
            for at in form.fields.indices where form.fields[at].need.takes == .words {
                form.fields[at].typed = words
            }
        }
        return form
    }

    /// Whether the server runs a command of the app in front as the core
    /// protocol's action; else it is run by its name.
    public func runsInApp(_ pane: Core.PaneId) -> Bool {
        offer(Self.runInApp, on: .pane(pane))?.allowed == true
    }

    // MARK: What is typed

    /// The rows with every word typed in their words or tags, best first: by
    /// how each word fits the row's (3 a whole word, 2 its start, 1 inside
    /// it), as the server's lists rank theirs (crates/ui/src/rank.rs).
    public func matching(_ typed: String) -> [Row] {
        let terms = typed.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
        if terms.isEmpty { return rows }
        let scored = rows.enumerated().compactMap { at, row -> (row: Row, at: Int, score: Int)? in
            let text = ([row.words] + row.tags.map { "#\($0)" }).joined(separator: " ").lowercased()
            guard terms.allSatisfy(text.contains) else { return nil }
            let words = text.split { !$0.isLetter && !$0.isNumber }
            let score = terms.map { term in
                words.map { $0 == term ? 3 : $0.hasPrefix(term) ? 2 : $0.contains(term) ? 1 : 0 }
                    .max() ?? 0
            }.reduce(0, +)
            return (row, at, score)
        }
        return scored.sorted {
            let isAllowed = ($0.row.whyNot == nil, $1.row.whyNot == nil)
            if isAllowed.0 != isAllowed.1 { return isAllowed.0 }
            return $0.score == $1.score ? $0.at < $1.at : $0.score > $1.score
        }.map(\.row)
    }
}

extension Command {
    /// The key that runs it now, in the Mac's marks: the one every Mac app
    /// has for it while the menu bar has that, else its own.
    public func pressed(_ keys: KeyTable?) -> String {
        if let mac = Self.macs[name], keys?.givesMenus(mac) == true {
            return "⌘\(String(Character(mac)).uppercased())"
        }
        return written
    }
}
