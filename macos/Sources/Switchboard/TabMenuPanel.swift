import AppKit
import SwitchboardKit

/// A tab's menu in the sidebar, beside its row (board 244): what its Claude
/// asks and what can be done to the tab, the first there at once and the rest
/// once the server has said; and the list of the repositories to filter it to.
final class TabMenuPanel {
    struct Outside {
        let window: () -> NSWindow
        let client: () -> CoreClient?
        let commands: () -> [Command]
        /// Does what was offered, asking first for what it needs.
        let take: (Core.Offer, Core.Target) -> Void
        let go: (Core.TabId) -> Void
        let say: (String) -> Void
    }

    private let outside: Outside
    private(set) var shown: (panel: KeyPanel, model: OptionsModel)?
    private var watch: Any?
    /// Takes the repository picked in the list of them.
    private var pick: (String?) -> Void = { _ in }

    init(_ outside: Outside) { self.outside = outside }

    /// Opens it at a place on the screen, on going to the tab or on what
    /// comes first.
    func open(of id: Core.TabId, toGo: Bool, at place: NSPoint?) {
        close()
        guard let client = outside.client(), let tab = client.tab(id) else { return Beep.play() }
        let asks = client.parts.prompt(of: tab)
        let first = OptionsMenu.first(of: tab, asking: asks, keys: KeyTable.current)
        let model = OptionsModel(OptionsMenu(of: tab, asking: asks))
        model.menu.start(first, choosing: toGo ? first.count - 1 : 0)
        show(model, at: place)
        let panes = tab.panes.filter { client.panes[$0]?.runsClaude == true }
        var told: [Core.PaneId: [OptionsMenu.Option]] = [:]
        for pane in panes {
            client.offers(on: .pane(pane)) { told[pane] = OptionsMenu.Option.offered($0, on: .pane(pane)).filter(OptionsMenu.isTold) }
        }
        // Answered in the order they were asked, so the panes' are there.
        client.offers(on: .tab(id)) { [weak self] offers in
            guard let self, shown?.model === model else { return }
            model.menu.add(
                panes.flatMap { told[$0] ?? [] }
                    + OptionsMenu.offered(
                        offers, of: id, actions: client.actions, commands: outside.commands(), keys: KeyTable.current))
        }
    }

    /// Opens the list of repositories in the window's middle.
    func open(_ repositories: OptionsMenu, pick: @escaping (String?) -> Void) {
        close()
        self.pick = pick
        let model = OptionsModel(repositories)
        show(model, at: nil)
    }

    private func show(_ model: OptionsModel, at place: NSPoint?) {
        let panel = KeyPanel(.floating, OptionsView(model: model) { [weak self] in self?.take($0) })
        panel.press = { [weak self] in self?.press($0) ?? false }
        shown = (panel, model)
        let window = outside.window()
        panel.place(over: window, at: place)
        window.addChildWindow(panel, ordered: .above)
        panel.makeKey()
        watch = panel.watchClicksElsewhere { [weak self] in self?.close() }
    }

    func close() {
        watch.map(NotificationCenter.default.removeObserver)
        watch = nil
        guard let (panel, _) = shown else { return }
        shown = nil
        let (under, hadKeys) = (panel.parent, panel.isKeyWindow)
        under?.removeChildWindow(panel)
        panel.orderOut(nil)
        if hadKeys { under?.makeKeyAndOrderFront(nil) }
    }

    private func press(_ event: NSEvent) -> Bool {
        guard let model = shown?.model else { return false }
        let press = KeyMap.press(for: event, keys: KeyTable.current, isEasy: false)
        let written = outside.commands().written(press, event, KeyTable.current)
        if let its = model.menu.option(by: written) {
            take(.take(its))
            return true
        }
        switch press {
        case .key(let key), .program(let key): model.menu.press(key).map(take)
        case .text: KeyMap.keys(typing: event.characters ?? "").forEach { model.menu.press($0).map(take) }
        case .mac: return false
        }
        return true
    }

    private func take(_ outcome: OptionsMenu.Outcome) {
        guard case .take(let option) = outcome else { return close() }
        // Its why is under the options.
        if option.whyNot != nil { return Beep.play() }
        close()
        switch option.does {
        case .action(let offer, let target): outside.take(offer, target)
        case .goTo(let tab): outside.go(tab)
        case .repository(let key): pick(key)
        case .answer(let prompt, let number):
            guard let client = outside.client() else { return outside.say(Actions.notAnswering) }
            client.run("answer", on: .prompt(prompt), given: ["choice": [String(number)]])
        case .nextNeedy, .several, .settings, .today, .calendarDay, .merged, .link, .usage, .sort, .reopenOnly, .foldMerged:
            break
        }
    }
}
