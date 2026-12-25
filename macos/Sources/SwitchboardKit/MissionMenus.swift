import Foundation

/// What can be done to an item or a view of mission control's, once the
/// server has said: moved through, searched and taken by the keys every menu
/// of the workspace's has (docs/guide.md, "Menus").
public struct OptionsMenu: Equatable {
    public struct Option: Equatable {
        public enum Does: Equatable {
            case action(Core.Offer, on: Core.Target)
            case goTo(Core.TabId)
            case nextNeedy, several, settings
            /// Chooses today in Reminders' month or the Calendar.
            case today
            /// Shows or hides a repository's merged worktrees in the Work map.
            case merged(String)
            /// Opens one of the links of what is read beside the list.
            case link(URL)
            /// Shows Usage's week, or its today.
            case usage(ofWeek: Bool)
            /// Sorts the Resources view's table by a column, or turns its
            /// order round.
            case sort(ResourceSort)
            /// Reopen's rows: those of one kind, or of every one.
            case reopenOnly(MissionControl.ReopenKind?)
            /// Shows Reopen's merged worktrees, or folds them again.
            case foldMerged
            /// Shows another day of the calendar.
            case calendarDay(by: Int)
            /// Filters the sidebar to a repository, or to none.
            case repository(String?)
            /// Answers what a Claude asks, by an option's number.
            case answer(Core.PromptId, Int)
        }

        public let words: String
        /// More on it, under the words.
        public let detail: String
        public let does: Does
        /// The key that runs it, in the Mac's marks, or an answer's number.
        public let key: String
        /// Why it can't be done now.
        public let whyNot: String?
        public var isAnswer: Bool { if case .answer = does { true } else { false } }

        public init(
            _ words: String, _ does: Does, detail: String = "", key: String = "", whyNot: String? = nil
        ) {
            (self.words, self.does, self.detail, self.key) = (words, does, detail, key)
            self.whyNot = whyNot
        }

        /// What is offered of a thing now, those it doesn't allow left out.
        public static func offered(_ offers: [Core.Offer], on target: Core.Target) -> [Option] {
            offers.filter(\.allowed).map { Option($0.words, .action($0, on: target)) }
        }
    }

    public enum Outcome: Equatable { case close, take(Option) }

    public let title: String
    /// More of it, under the title, and what is said of that.
    public let detail: String
    public let note: String
    /// Whether a number picks by the place in the list, rather than what has
    /// it as its key.
    public let isNumbered: Bool
    /// None until the server has said.
    public private(set) var options: [Option]?
    public private(set) var filter: TypedLine?
    public private(set) var isFiltering = false
    private var at = 0
    /// Return came before the options: it takes the first.
    private var takesFirst = false

    public init(_ title: String) {
        (self.title, detail, note, isNumbered) = (title, "", "", true)
    }

    init(_ title: String, detail: String, note: String) {
        (self.title, self.detail, self.note, isNumbered) = (title, detail, note, false)
    }

    public var shown: [Option] {
        let terms = (filter?.text ?? "").lowercased().split(whereSeparator: \.isWhitespace)
        return (options ?? []).filter { option in terms.allSatisfy { option.words.lowercased().contains($0) } }
    }

    /// The place of the one chosen among those shown.
    public var chosen: Int { min(at, max(0, shown.count - 1)) }

    /// Gives it its options; the outcome of a Return that waited for them.
    public mutating func hold(_ options: [Option]) -> Outcome? {
        self.options = options
        return takesFirst ? options.first.map(Outcome.take) : nil
    }

    /// Its options so far, one of them chosen.
    public mutating func start(_ options: [Option], choosing at: Int) { (self.options, self.at) = (options, at) }

    /// The rest of them, after those.
    public mutating func add(_ options: [Option]) { self.options = (self.options ?? []) + options }

    /// What is read beside the list has these links, in place of the ones it
    /// had, once there are options for them to follow.
    public mutating func link(_ links: [Option]) {
        guard let options else { return }
        self.options = options.filter { if case .link = $0.does { false } else { true } } + links
    }

    public mutating func light(_ at: Int) { self.at = at }

    public mutating func press(_ pressed: Key) -> Outcome? {
        let key = pressed.normalized
        if isFiltering {
            switch key {
            case Key(.named("Esc")):
                (filter, isFiltering) = (nil, false)
                return nil
            case Key(.named("Enter")), Key(.named("Down")), Key(.named("Up")),
                Key(.char("n"), Mods(ctrl: true)), Key(.char("p"), Mods(ctrl: true)):
                break
            case let key:
                if filter?.take(key) == true { at = 0 }
                return nil
            }
        }
        switch key {
        case Key(.char("j")), Key(.named("Down")), Key(.char("n"), Mods(ctrl: true)), Key(.named("Tab")): move(1)
        case Key(.char("k")), Key(.named("Up")), Key(.char("p"), Mods(ctrl: true)), Key(.named("BackTab")): move(-1)
        case Key(.char("g")): at = 0
        case Key(.char("G")): at = max(0, shown.count - 1)
        case Key(.char("/")): (filter, isFiltering) = (filter ?? TypedLine(), true)
        case Key(.named("Enter")), Key(.char(" ")):
            if options == nil { takesFirst = true }
            return shown.isEmpty ? nil : .take(shown[chosen])
        case Key(.named("Esc")), Key(.char("q")), Key(.char("w"), Mods(alt: true)): return .close
        case Key(.char("c"), Mods(ctrl: true)): return .close
        default:
            guard key.mods == Mods(), case .char(let scalar) = key.code else { return nil }
            if !isNumbered { return shown.first { $0.key == String(Character(scalar)) }.map(Outcome.take) }
            guard let number = Int(String(Character(scalar))), shown.indices.contains(number - 1)
            else { return nil }
            return .take(shown[number - 1])
        }
        return nil
    }

    private mutating func move(_ by: Int) {
        if !shown.isEmpty { at = min(max(chosen + by, 0), shown.count - 1) }
    }
}

/// "Several views at once…": the views picked, in order, and how they stand.
public struct ViewsPicker: Equatable {
    public enum Focus: Equatable { case views, layout, cancel, show }
    public enum Outcome: Equatable { case close, show(MissionControl.Several) }

    public let headings: [MissionControl.Heading]
    public private(set) var picked: MissionControl.Several
    public private(set) var chosen: Core.ViewId
    public private(set) var focus = Focus.views
    /// Why the last pick wasn't taken.
    public private(set) var wrong: String?

    /// It starts from what was picked last, those of it still there.
    public init(_ headings: [MissionControl.Heading], picked: MissionControl.Several) {
        self.headings = headings
        let there = headings.flatMap(\.views).map(\.id)
        self.picked = picked
        self.picked.views = picked.views.filter(there.contains)
        chosen = self.picked.views.first ?? MissionControl.tabs
    }

    private var views: [Core.ViewId] { headings.flatMap(\.views).map(\.id) }

    public mutating func pick(_ view: Core.ViewId) {
        (chosen, focus, wrong) = (view, .views, nil)
        if let at = picked.views.firstIndex(of: view) {
            picked.views.remove(at: at)
        } else if picked.views.count < MissionControl.Several.most {
            picked.views.append(view)
        } else {
            wrong = "Up to four at once"
        }
    }

    public mutating func lay(_ layout: MissionControl.Several.Layout) { picked.layout = layout }

    /// Shows them; none until one is picked.
    public mutating func show() -> Outcome? {
        if picked.views.isEmpty { wrong = "Pick a view first" }
        return picked.views.isEmpty ? nil : .show(picked)
    }

    public mutating func press(_ pressed: Key) -> Outcome? {
        let key = pressed.normalized
        let stops: [Focus] = [.views, .layout, .cancel, .show]
        let at = stops.firstIndex(of: focus) ?? 0
        switch key {
        case Key(.named("Esc")), Key(.char("q")), Key(.char("w"), Mods(alt: true)): return .close
        case Key(.named("Enter")): return focus == .cancel ? .close : show()
        case Key(.named("Tab")): focus = stops[(at + 1) % stops.count]
        case Key(.named("BackTab")): focus = stops[(at + 3) % stops.count]
        case Key(.char(" ")):
            switch focus {
            case .views: pick(chosen)
            case .layout: moveLayout(1)
            case .cancel: return .close
            case .show: return show()
            }
        case Key(.char("J")): reorder(1)
        case Key(.char("K")): reorder(-1)
        case Key(.char("1")): lay(.grid)
        case Key(.char("2")): lay(.oneTwo)
        case Key(.char("3")): lay(.side)
        case Key(.char("j")), Key(.named("Down")), Key(.char("n"), Mods(ctrl: true)): move(1)
        case Key(.char("k")), Key(.named("Up")), Key(.char("p"), Mods(ctrl: true)): move(-1)
        case Key(.char("l")), Key(.named("Right")): sideways(1)
        case Key(.char("h")), Key(.named("Left")): sideways(-1)
        default: break
        }
        return nil
    }

    private mutating func move(_ by: Int) {
        guard let at = views.firstIndex(of: chosen) else { return }
        (chosen, focus) = (views[min(max(at + by, 0), views.count - 1)], .views)
    }

    private mutating func sideways(_ by: Int) {
        switch focus {
        case .views: break
        case .layout: moveLayout(by)
        case .cancel, .show: focus = by > 0 ? .show : .cancel
        }
    }

    private mutating func moveLayout(_ by: Int) {
        let all = MissionControl.Several.Layout.allCases
        let at = all.firstIndex(of: picked.layout) ?? 0
        picked.layout = all[(at + by + all.count) % all.count]
    }

    private mutating func reorder(_ by: Int) {
        guard let at = picked.views.firstIndex(of: chosen), picked.views.indices.contains(at + by) else { return }
        picked.views.swapAt(at, at + by)
    }
}
