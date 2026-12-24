import Foundation

/// What a view of the app's own shows of a tab (`native::wire::Viewed`).
public enum Viewed: Decodable, Equatable {
    /// `several` is whether the tab follows others to choose from, and `own`
    /// whether this is of the branch it has checked out.
    case pr(Core.PrId, several: Bool, own: Bool)
    case ticket(Core.TicketId)

    private enum Kind: String, CodingKey { case Pr, Ticket }
    private struct Pr: Decodable {
        let pr: Core.PrId
        let several: Bool
        let own: Bool
    }

    public init(from decoder: Decoder) throws {
        let of = try decoder.container(keyedBy: Kind.self)
        if let pr = try of.decodeIfPresent(Pr.self, forKey: .Pr) {
            self = .pr(pr.pr, several: pr.several, own: pr.own)
        } else {
            self = .ticket(try of.decode(String.self, forKey: .Ticket))
        }
    }

    public var target: Core.Target {
        switch self {
        case .pr(let pr, _, _): .pr(pr)
        case .ticket(let ticket): .ticket(ticket)
        }
    }

    /// What its commands start with.
    public var command: String {
        if case .pr = self { "pr-view" } else { "ticket-view" }
    }
}

/// One the server opens by a pane (`native::wire::AppView`), and where the app
/// has it from then on.
public struct AppView: Decodable, Equatable {
    public let shown: Viewed
    public let over: Int
    /// Whether it goes over the pane, else in half of the pane's room.
    public var covers: Bool
    /// Whether it has the keys while the pane is the one in front.
    public var keys: Bool

    public init(_ shown: Viewed, over: Int, covers: Bool, keys: Bool) {
        (self.shown, self.over, self.covers, self.keys) = (shown, over, covers, keys)
    }
}

/// The app's own view of a tab's PR or ticket: what it shows, and what its
/// keys do, the pane views' (src/views/pager.rs).
public struct WorkView: Equatable {
    public enum Whole: Equatable {
        case pr(Core.WholePr)
        case ticket(Core.WholeTicket)

        /// This with `now`'s word on its read, where only this was read whole.
        func kept(over now: Whole) -> Whole? {
            switch (self, now) {
            case (.pr(var held), .pr(let now)) where held.about != nil && now.about == nil:
                held.pr.read = now.pr.read
                return .pr(held)
            case (.ticket(var held), .ticket(let now)) where held.about != nil && now.about == nil:
                held.ticket.read = now.ticket.read
                return .ticket(held)
            default: return nil
            }
        }
    }

    /// What a menu can do, by the pane views' names for it.
    public enum Offer: String {
        case open
        case resolve = "resolve-conflicts"
        case failing = "failing-checks"
        case others = "tab-prs"
        case again = "read-again"
    }

    public struct Choice: Equatable {
        public let words: String
        public let key: String
        public let does: Do
    }

    /// The view's, or a card's.
    public struct Menu: Equatable {
        public let choices: [Choice]
        public var lit = 0
        /// Where it was clicked open, in the view.
        public let at: CGPoint?
    }

    /// What a key or a click comes to that isn't the view's own to change.
    public enum Do: Equatable {
        case offer(Offer)
        case find(Find)
        case open(String)
        case copy(String)
        case close
        case scroll(Scroll)
        /// Brings a place into sight.
        case show(String)
    }

    /// A step of its search, which goes back to it (`find`): what is typed asked for,
    /// looked for or left, and a match after or before the one it is at.
    public enum Find: Equatable { case ask, look, leave, next, last }

    /// By lines, by parts of what is in sight, or to an end.
    public enum Scroll: Equatable { case lines(Int), pages(Double), top, end }

    public private(set) var shown: Viewed
    public private(set) var whole: Whole?
    /// Why it couldn't be read.
    public private(set) var failure: String?
    /// The card or row Tab chose.
    public private(set) var chosen: String?
    public private(set) var menu: Menu?
    /// What is typed to look for, while it is, and what was looked for last.
    public private(set) var typing: String?
    public private(set) var sought = ""
    /// The place the search is at.
    public private(set) var found: String?

    public init(_ shown: Viewed) { self.shown = shown }

    public mutating func show(_ now: Viewed) {
        if now.target != shown.target { self = WorkView(now) } else { shown = now }
    }

    public mutating func take(_ now: Whole) {
        failure = nil
        // One not read whole yet, or that couldn't be, as when what it is
        // read from changes, says only how its read goes: what is shown stays.
        whole = whole?.kept(over: now) ?? now
        guard let page = page(at: .now) else { return }
        if let chosen, !page.stops.contains(chosen) { self.chosen = nil }
        if let found, !page.places.contains(where: { $0.id == found }) { self.found = nil }
    }

    public mutating func fail(_ why: String) { failure = why }

    public func page(at now: Date) -> WorkPage? {
        switch whole {
        case .pr(let pr): WorkPage(pr, now: now)
        case .ticket(let ticket): WorkPage(ticket, now: now)
        case nil: nil
        }
    }

    private var page: WorkPage? { page(at: .now) }

    // MARK: Its menus

    /// What it can do now.
    public var offers: [Offer] {
        guard let page else { return [] }
        var offers: [Offer] = page.url == nil ? [] : [.open]
        if case .pr(let pr) = whole, case .pr(_, let several, let own) = shown {
            if own, pr.about?.merge?.conflicts == true { offers.append(.resolve) }
            if own, pr.about?.merge?.checksFail == true { offers.append(.failing) }
            if several { offers.append(.others) }
        }
        return offers + [.again]
    }

    private var isOnGitHub: Bool {
        page?.url.flatMap { URL(string: $0)?.host() } == "github.com"
    }

    private func words(_ offer: Offer) -> String {
        switch offer {
        case .open: isOnGitHub ? "Open it on GitHub" : "Open it"
        case .resolve: "Type /resolve-conflicts into this tab's Claude"
        case .failing: "See the failing checks"
        case .others: "Show another of this tab's PRs"
        case .again: "Read it again"
        }
    }

    public mutating func openMenu(at: CGPoint? = nil) {
        var choices = offers.map { offer in
            let key = offer == .again ? "R" : offer == .open ? "O" : ""
            return Choice(words: words(offer), key: key, does: .offer(offer))
        }
        if page != nil { choices.append(Choice(words: "Find in it", key: "/", does: .find(.ask))) }
        if !matches.isEmpty {
            choices.append(Choice(words: "Go to the next match", key: "N", does: .find(.next)))
            choices.append(Choice(words: "Go to the match before", key: "⇧N", does: .find(.last)))
        }
        if !choices.isEmpty { menu = Menu(choices: choices, at: at) }
    }

    /// Enter's, on a card or a row, and a click's.
    public mutating func act(on id: String, at: CGPoint? = nil) -> [Do] {
        chosen = id
        guard let page else { return [] }
        if let url = page.rows.first(where: { $0.id == id })?.url { return [.open(url)] }
        guard let card = page.cards.first(where: { $0.id == id }) else { return [] }
        var choices = [Choice(words: "Copy its text", key: "", does: .copy(card.whole))]
        if let url = card.url {
            choices.insert(Choice(words: words(.open), key: "", does: .open(url)), at: 0)
        }
        menu = Menu(choices: choices, at: at)
        return []
    }

    public mutating func light(_ at: Int) { menu?.lit = at }
    public mutating func closeMenu() { menu = nil }

    public mutating func choose(_ at: Int) -> [Do] {
        guard let menu, menu.choices.indices.contains(at) else { return [] }
        self.menu = nil
        return [menu.choices[at].does]
    }

    // MARK: Its keys

    /// A key while it has them.
    public mutating func press(_ pressed: Key) -> [Do] {
        let key = pressed.normalized
        if typing != nil { return type(key) }
        if menu != nil { return pressMenu(key) }
        switch (key.code, key.mods.ctrl) {
        case (.char("j"), false), (.named("Down"), false), (.char("e"), true), (.char("n"), true):
            return [.scroll(.lines(1))]
        case (.char("k"), false), (.named("Up"), false), (.char("y"), true), (.char("p"), true):
            return [.scroll(.lines(-1))]
        case (.char("g"), false), (.named("Home"), false): return [.scroll(.top)]
        case (.char("G"), false), (.named("End"), false): return [.scroll(.end)]
        case (.char("d"), _): return [.scroll(.pages(0.5))]
        case (.char("u"), _): return [.scroll(.pages(-0.5))]
        case (.char(" "), false), (.char("f"), _), (.named("PageDown"), false):
            return [.scroll(.pages(key.mods.shift ? -1 : 1))]
        case (.char("b"), _), (.named("PageUp"), false): return [.scroll(.pages(-1))]
        case (.char("/"), false): return find(.ask)
        case (.char("n"), false): return find(.next)
        case (.char("N"), false): return find(.last)
        case (.named("Tab"), false): return step(1)
        case (.named("BackTab"), false): return step(-1)
        case (.named("Enter"), false): return chosen.map { act(on: $0) } ?? []
        case (.char("m"), false): openMenu()
        case (.char("r"), false): return [.offer(.again)]
        case (.char("o"), false): return offers.contains(.open) ? [.offer(.open)] : []
        case (.char("q"), false), (.named("Esc"), false): return [.close]
        default: break
        }
        return []
    }

    private mutating func pressMenu(_ key: Key) -> [Do] {
        guard let menu else { return [] }
        let count = menu.choices.count
        switch (key.code, key.mods.ctrl) {
        case (.char("j"), false), (.named("Down"), _), (.char("n"), true), (.named("Tab"), _):
            self.menu?.lit = (menu.lit + 1) % count
        case (.char("k"), false), (.named("Up"), _), (.char("p"), true), (.named("BackTab"), _):
            self.menu?.lit = (menu.lit + count - 1) % count
        case (.char("g"), false): self.menu?.lit = 0
        case (.char("G"), false): self.menu?.lit = count - 1
        case (.named("Enter"), _), (.char(" "), false): return choose(menu.lit)
        case (.named("Esc"), _), (.char("q"), false), (.char("m"), false): self.menu = nil
        default: break
        }
        return []
    }

    private mutating func step(_ by: Int) -> [Do] {
        let stops = page?.stops ?? []
        if stops.isEmpty { return [] }
        let at = chosen.flatMap(stops.firstIndex)
        let to = at.map { ($0 + by + stops.count) % stops.count } ?? (by > 0 ? 0 : stops.count - 1)
        chosen = stops[to]
        return [.show(stops[to])]
    }

    // MARK: Searching

    public mutating func find(_ step: Find) -> [Do] {
        switch step {
        case .ask: typing = ""
        case .leave: typing = nil
        case .next: return seek(1)
        case .last: return seek(-1)
        case .look:
            if let typed = typing, !typed.isEmpty { (sought, found) = (typed, nil) }
            typing = nil
            return seek(1)
        }
        return []
    }

    private mutating func type(_ key: Key) -> [Do] {
        guard let typed = typing else { return [] }
        switch key.code {
        case .named("Esc"): return find(.leave)
        case .named("Enter"): return find(.look)
        // Backspace past its start leaves it, as in the pane views.
        case .named("Backspace"): typing = typed.isEmpty ? nil : String(typed.dropLast())
        case .char("u") where key.mods.ctrl: typing = ""
        case .char(let scalar) where !key.mods.ctrl: typing = typed + String(Character(scalar))
        default: break
        }
        return []
    }

    /// What is pasted goes in the search, on its one line, and nowhere else.
    public mutating func paste(_ text: String) {
        guard let typed = typing else { return }
        typing = typed + text.split(whereSeparator: \.isNewline).joined(separator: " ")
    }

    /// The places that have what is looked for.
    public var matches: [String] {
        if sought.isEmpty { return [] }
        let found = (page?.places ?? []).filter { $0.words.range(of: sought, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
        return found.map(\.id)
    }

    private mutating func seek(_ by: Int) -> [Do] {
        let matches = matches
        if matches.isEmpty { return [] }
        let at = found.flatMap(matches.firstIndex)
        let to = at.map { ($0 + by + matches.count) % matches.count } ?? (by > 0 ? 0 : matches.count - 1)
        found = matches[to]
        return [.show(matches[to])]
    }
}
