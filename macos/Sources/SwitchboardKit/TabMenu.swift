import Foundation

/// A tab's menu in the sidebar (board 244): what its Claude asks, answered by
/// an option's number, then going to the tab and what can be done to it, each
/// with the key that runs it.
extension OptionsMenu {
    /// The most of what a Claude asks a menu shows, which has no way to scroll
    /// it: with more, it is answered in its pane.
    private static let (lines, columns) = (10, 36)

    public init(of tab: Core.Tab, asking prompt: Core.Prompt?) {
        guard let prompt else {
            self.init("\(tab.number) \(tab.name)", detail: "", note: "")
            return
        }
        let asked = prompt.question.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: true)
        let answered = prompt.answers.map { "\($0.question)  \($0.answer ?? "not answered")" }
        let detail = asked.dropFirst().map(String.init) + answered
        self.init(
            asked.first.map(String.init) ?? "Claude asks", detail: detail.joined(separator: "\n"),
            note: Self.isAnswered(prompt) ? "" : "Answer it in the tab, which shows all of it.")
    }

    /// Whether a prompt is shown whole here, and answered with one option.
    private static func isAnswered(_ prompt: Core.Prompt) -> Bool {
        let shown = prompt.question.split(separator: "\n") + prompt.answers.map { "\($0.question)  \($0.answer ?? "")" }
        let rows = shown.reduce(0) { $0 + ($1.count + columns - 1) / columns }
        return !prompt.several && !prompt.moreInPane && rows <= lines
    }

    /// The options there are before the server says what can be done: the
    /// answers, but the one in your own words, and going to the tab.
    public static func first(of tab: Core.Tab, asking prompt: Core.Prompt?, keys: KeyTable?) -> [Option] {
        let answered = prompt.flatMap { isAnswered($0) ? $0 : nil }
        let answers = (answered?.options ?? []).filter { $0.number != answered?.words }.map { option in
            Option(
                option.words, .answer(answered!.id, option.number), detail: option.detail,
                key: String(option.number))
        }
        let its = keys.flatMap { $0.tabs.indices.contains(tab.number - 1) ? $0.tabs[tab.number - 1].written : nil }
        return answers + [Option("Go to tab", .goTo(tab.id), key: alone(its))]
    }

    /// The commands that do what an offer of another name does, none of them
    /// an action of the core protocol's.
    private static let named = [
        "open-diff": "diff", "open-lazygit": "lazygit", "show-tab-title": "tab-title",
        "show-another-pr": "tab-prs", "set-tab-status": "tab-status", "wait-on-tab": "tab-wait-on",
    ]

    /// A key pressed alone: one after the prefix isn't pressed in a menu.
    private static func alone(_ key: String?) -> String { key.flatMap { $0.contains(" ") ? nil : $0 } ?? "" }

    /// What is told to the Claude in a pane, the rest offered of one being the
    /// pane's.
    public static func isTold(_ option: Option) -> Bool {
        guard case .action(let offer, on: .pane) = option.does else { return false }
        return ["message", "decline-and-say", "stop"].contains(offer.action)
    }

    /// What the server offers of a tab, those not allowed last.
    public static func offered(
        _ offers: [Core.Offer], of tab: Core.TabId, actions: [Core.Action], commands: [Command], keys: KeyTable?
    ) -> [Option] {
        let options = offers.map { offer in
            let action = actions.first { $0.name == offer.action && $0.on == .tab }
            // The app's command of this name evens out its own panes.
            let name = offer.action == "default-width" ? nil : named[offer.action] ?? offer.action
            let command =
                commands.first { $0.actions.contains(offer.action) && !$0.hidden }
                ?? commands.first { $0.name == name && !$0.hidden }
            // One of two its key goes between is run by it while it is the
            // one that can be.
            let isKeys = (command?.actions.count ?? 0) < 2 || offer.allowed
            let isPalette = offer.action == "open-palette"
            let pressed = isPalette ? keys?.palette.written ?? "" : isKeys ? command?.pressed(keys) ?? "" : ""
            let key = alone(pressed)
            // A terminal's menu writes some keys in the words.
            let words = key.isEmpty ? offer.words : offer.words.replacing(#/ \(M-[^)]+\)/#, with: "")
            let needsMore = action?.needs.isEmpty == false && !words.hasSuffix("…")
            return Option(
                words + (needsMore ? "…" : ""), .action(offer, on: .tab(tab)), key: key,
                whyNot: offer.allowed ? nil : offer.whyNot ?? "It can't be done now.")
        }
        return options.filter { $0.whyNot == nil } + options.filter { $0.whyNot != nil }
    }

    /// The option a key of the workspace's runs, written in the Mac's marks.
    public func option(by written: String) -> Option? {
        written.isEmpty ? nil : (options ?? []).first { $0.key == written }
    }
}

extension Core.Parts {
    /// What a tab's Claude asks, the first pane's where more than one does.
    public func prompt(of tab: Core.Tab) -> Core.Prompt? {
        prompts.values.filter { tab.panes.contains($0.pane) }.min { $0.pane < $1.pane }
    }
}
