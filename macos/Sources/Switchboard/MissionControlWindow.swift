import AppKit
import SwiftUI
import SwitchboardKit

/// Mission control as it stands, and what is read beside its list.
final class MissionControlModel: ObservableObject {
    @Published var control: MissionControl
    /// The PR or the ticket read beside the list, once it has come.
    @Published fileprivate(set) var whole: Whole?

    struct Whole: Equatable {
        let of: Core.Target
        let reply: Core.Reply
    }

    init(_ control: MissionControl) { self.control = control }

    var read: Core.Reply? { whole?.of == control.reading ? whole?.reply : nil }
}

/// Mission control's window, drawn from the core protocol's views (boards 249
/// and 250): the server says which view to open it on, and is told the one in
/// front, a place of the workspace's to come back to. Its keys are its own
/// (`MissionControl.press`), but for the workspace's `M-` ones, which go to
/// the server.
final class MissionControlWindow: NSObject, NSWindowDelegate {
    /// What the rest of the app does for it.
    struct Outside {
        let send: (ToServer) -> Void
        /// What the workspace has in front, which its keys act on.
        let on: () -> On?
        let actions: Actions
        let keys: () -> KeyTable?
        let showWorkspace: () -> Void
        let openLink: (URL) -> Void
    }

    private let window: NSWindow
    private let outside: Outside
    let model: MissionControlModel
    private var content: KeyView?
    private var isOpen = false
    /// Whether it was the last of the two windows to have the keys.
    private var isInFront = false
    private var told: Viewing?
    /// What was asked for whole, as the list had it then.
    private var asked: Asked?

    private struct Asked: Equatable {
        let target: Core.Target
        let pr: Core.Pr?
        let ticket: Core.Ticket?
        let view: Core.View?
        /// Which connection was asked: one lost took the answer with it.
        let connection: Int
    }

    private(set) var menu: (panel: KeyPanel, model: OptionsModel)?
    private(set) var picker: (panel: KeyPanel, model: ViewsPickerModel)?
    private(set) var keyList: KeyPanel?
    /// What closing the menu with nothing picked does.
    private var closing: OptionsMenu.Option?
    private var watch: Any?

    /// When an option was last taken: a box that opens then is its.
    private(set) var lastTaken = Date.distantPast
    private static let widths = "mission.widths"
    private static let several = "mission.several"
    private let kept: UserDefaults

    static func newWindow() -> NSWindow {
        NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1232, height: 820),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: true)
    }

    init(
        _ outside: Outside, pictures: Pictures, in window: NSWindow = newWindow(),
        kept: UserDefaults = .standard
    ) {
        (self.outside, self.window, self.kept) = (outside, window, kept)
        let widths = kept.data(forKey: Self.widths)
            .flatMap { try? JSONDecoder().decode(MissionControl.Widths.self, from: $0) }
        model = MissionControlModel(MissionControl(widths: widths ?? MissionControl.Widths()))
        super.init()
        let typing = Typing(send: { [weak self] in self?.take($0) }, keys: outside.keys)
        let content = KeyView(typing: typing)
        content.fills()
        content.show(
            MissionControlView(model: model, pictures: pictures) { [weak self] in self?.act($0) },
            look: Look(theme: .dark))
        self.content = content
        window.title = "Mission Control"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.minSize = NSSize(width: 820, height: 420)
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.contentView = content
        window.center()
        window.setFrameAutosaveName("mission-control")
    }

    // MARK: Opening and closing

    func hold(_ parts: Core.Parts) {
        if parts == model.control.parts { return isOpen ? ask() : () }
        change { $0.hold(parts) }
    }

    /// Opens on a view, as the server asked.
    func open(_ viewing: Viewing) {
        (isOpen, isInFront, told) = (true, true, viewing)
        closePanels()
        change { $0.open(viewing) }
        window.makeKeyAndOrderFront(nil)
        content.map { _ = window.makeFirstResponder($0) }
    }

    /// Closes it, and says so.
    func close() {
        guard isOpen else { return }
        // Its menu first, which may do something as it closes.
        closePanels()
        if told != nil { outside.send(.viewing(nil)) }
        closed()
    }

    /// The server has closed it, or has gone.
    func closed() {
        guard isOpen else { return }
        (isOpen, isInFront, told, asked) = (false, false, nil, nil)
        closePanels()
        window.orderOut(nil)
        outside.actions.leave(window)
        outside.showWorkspace()
    }

    /// The workspace's window has the keys.
    func leave() {
        isInFront = false
        tell()
    }

    /// The window while it is the one of the two last used.
    var inFront: NSWindow? { isOpen && isInFront ? window : nil }

    func windowDidBecomeKey(_ notification: Notification) {
        isInFront = isOpen
        tell()
    }

    func windowDidResize(_ notification: Notification) { outside.actions.layOut() }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        close()
        return false
    }

    // MARK: What changes it

    private func change(_ change: (inout MissionControl) -> Void) {
        let widths = model.control.widths
        var now = model.control
        change(&now)
        if now != model.control { model.control = now }
        if now.widths != widths {
            kept.set(try? JSONEncoder().encode(now.widths), forKey: Self.widths)
        }
        if isOpen { ask() }
        tell()
    }

    /// Tells the server which view is in front, once it differs.
    private func tell() {
        let now = isOpen && isInFront ? model.control.viewing : nil
        if now == told { return }
        told = now
        outside.send(.viewing(now))
    }

    /// Asks for what is read beside the list, and again once the list has it
    /// another way.
    private func ask() {
        guard let target = model.control.reading else { return asked = nil }
        let parts = model.control.parts
        var (pr, ticket, view): (Core.Pr?, Core.Ticket?, Core.View?)
        if case .pr(let id) = target { pr = parts.prs[id] }
        if case .ticket(let id) = target { (ticket, view) = (parts.tickets[id], parts.views[model.control.front]) }
        let now = Asked(
            target: target, pr: pr, ticket: ticket, view: view, connection: outside.actions.connections)
        if now == asked { return }
        asked = now
        outside.actions.whole(target) { [weak self] reply in
            guard let self, model.control.reading == target else { return }
            model.whole = MissionControlModel.Whole(of: target, reply: reply)
        }
    }

    private func take(_ sent: ToServer) {
        switch sent {
        case .key(let key, _): press(key)
        case .paste(let text, _):
            guard model.control.isFiltering || model.control.naming != nil else { return }
            let line = text.replacingOccurrences(of: "\n", with: " ")
            for key in KeyMap.keys(typing: line) { press(key) }
        default: break
        }
    }

    func press(_ key: Key) {
        var effect: MissionControl.Effect?
        let edges = outside.keys()?.edges ?? [:]
        change { effect = $0.press(key, edges: edges) }
        switch effect {
        case .close: close()
        case .send(let key): outside.send(.key(key, on: outside.on()))
        case .itemMenu: openItemMenu(at: nil)
        case .viewMenu: openViewMenu(at: nil)
        case .keys: openKeyList()
        case nil: break
        }
    }

    private func act(_ act: MissionControlView.Act) {
        switch act {
        case .show(let view): change { $0.show(view) }
        case .press(let row, let view):
            let isChosen = model.control.front == view && model.control.chosen(in: view)?.id == row
            change { $0.press(row, in: view) }
            if isChosen { openItemMenu(at: NSEvent.mouseLocation) }
        case .rowMenu(let row, let view):
            change { $0.press(row, in: view) }
            openItemMenu(at: NSEvent.mouseLocation)
        case .itemMenu: openItemMenu(at: NSEvent.mouseLocation)
        case .viewMenu(let view):
            change { $0.show(view) }
            openViewMenu(at: NSEvent.mouseLocation)
        case .filter: change { $0.startFilter() }
        case .read: change { $0.give(keysTo: .beside) }
        case .scroll(let lines): change { $0.scrollBeside(by: lines) }
        case .fits(let last, let rows): change { $0.besideFits(last: last, rows: rows) }
        case .rows(let count): change { $0.shownRows = count }
        case .views(let width): change { $0.resizeViews(to: width) }
        case .list(let width): change { $0.resizeList(to: width) }
        case .open(let url): outside.openLink(url)
        }
    }

    // MARK: Its menus

    private func openItemMenu(at place: NSPoint?) {
        let control = model.control
        guard let row = control.chosen(in: control.front) else { return }
        var first: [OptionsMenu.Option] = []
        var targets = [row.target]
        if case .tab(let id) = row.target, let tab = control.parts.tabs[id] {
            first = [OptionsMenu.Option("Go to the tab", .goTo(id))]
            let asked = control.parts.prompts.values.filter { tab.panes.contains($0.pane) }
            targets = asked.sorted { $0.pane < $1.pane }.map { .prompt($0.id) } + targets
            targets += tab.panes.map(Core.Target.pane)
        }
        if case .setting = row.target { targets.append(.item(view: control.front, item: row.id)) }
        open(OptionsMenu(row.title), at: place, first, on: targets.filter { $0 != .nothing }) { option in
            // Of a pane only what its Claude is told: the rest is the pane's.
            guard case .action(let offer, on: .pane) = option.does else { return true }
            return ["message", "decline-and-say", "stop"].contains(offer.action)
        }
    }

    private func openViewMenu(at place: NSPoint?) {
        let control = model.control
        let (view, title) = (control.front, control.title(of: control.front))
        let isTabs = view == MissionControl.tabs
        var last = [OptionsMenu.Option("Several views at once…", .several)]
        if view != "settings", control.parts.views["settings"] != nil {
            last.append(OptionsMenu.Option("This view's settings", .settings))
        }
        if isTabs { last.insert(OptionsMenu.Option("Go to the next tab that needs you", .nextNeedy), at: 0) }
        open(OptionsMenu(title), at: place, [], on: [isTabs ? .nothing : .view(view)], then: last) { option in
            guard isTabs, case .action(let offer, _) = option.does else { return true }
            return offer.action == "close-merged-tabs"
        }
    }

    /// Opens a menu at once, and fills it when the server has said what can
    /// be done.
    private func open(
        _ menu: OptionsMenu, at place: NSPoint?, _ first: [OptionsMenu.Option], on targets: [Core.Target],
        then last: [OptionsMenu.Option] = [], keep: @escaping (OptionsMenu.Option) -> Bool
    ) {
        closePanels()
        let options = OptionsModel(menu)
        let panel = KeyPanel(
            .floating, OptionsView(model: options) { [weak self] in self?.take($0) })
        panel.press = { [weak self] in self?.pressMenu($0) ?? false }
        self.menu = (panel, options)
        put(up: panel, at: place)
        outside.actions.offers(on: targets) { [weak self] offered in
            guard let self else { return }
            // Closing an Inbox notification's menu marks it read, as in a
            // terminal, so that isn't listed.
            var (offered, whenClosed): ([OptionsMenu.Option], OptionsMenu.Option?) = (offered, nil)
            if case .item(view: "inbox", _)? = targets.first {
                whenClosed = offered.first(where: Self.marksRead)
                offered.removeAll(where: Self.marksRead)
            }
            guard self.menu?.model === options else {
                // Closed before it was filled.
                if case .action(let offer, let target)? = whenClosed?.does { outside.actions.take(offer, on: target) }
                return
            }
            closing = whenClosed
            let outcome = options.menu.hold(first + offered.filter(keep) + last)
            // As large as what it now holds, from its top.
            self.put(panel, at: place)
            outcome.map(self.take)
        }
    }

    private func pressMenu(_ event: NSEvent) -> Bool {
        guard let options = menu?.model else { return false }
        return pressed(event) { options.menu.press($0).map(take) }
    }

    private static func marksRead(_ option: OptionsMenu.Option) -> Bool {
        if case .action(let offer, _) = option.does { offer.action == "mark-read" } else { false }
    }

    private func take(_ outcome: OptionsMenu.Outcome) {
        if case .take = outcome { closing = nil }
        closePanels()
        guard case .take(let option) = outcome else { return }
        switch option.does {
        case .action(let offer, let target):
            lastTaken = .now
            outside.actions.take(offer, on: target)
        case .goTo(let tab): go(to: tab)
        case .nextNeedy:
            // The server's walk, as its key's: the flagged tabs, those whose
            // build fails and the notifications come after.
            close()
            outside.send(.run("next-needs-you", on: outside.on()))
        case .several: openPicker()
        case .settings:
            let title = model.control.title(of: model.control.front)
            change { $0.open(Viewing(view: "settings", filter: title)) }
        }
    }

    private func go(to tab: Core.TabId) {
        close()
        outside.send(.open(tab: tab))
    }

    private func openPicker() {
        let last = kept.data(forKey: Self.several)
            .flatMap { try? JSONDecoder().decode(MissionControl.Several.self, from: $0) }
        let picked = model.control.several ?? last ?? .usual
        let choice = ViewsPickerModel(ViewsPicker(model.control.headings, picked: picked))
        let panel = KeyPanel(
            .floating, ViewsPickerView(model: choice) { [weak self] in self?.take($0) })
        panel.press = { [weak self] event in
            self?.pressed(event) { choice.picker.press($0).map { self?.take($0) } } ?? false
        }
        picker = (panel, choice)
        put(up: panel, at: nil)
    }

    private func take(_ outcome: ViewsPicker.Outcome) {
        closePanels()
        guard case .show(let several) = outcome else { return }
        kept.set(try? JSONEncoder().encode(several), forKey: Self.several)
        change { $0.showSeveral(several) }
    }

    private func openKeyList() {
        let panel = KeyPanel(.floating, MissionKeysView())
        panel.press = { [weak self] event in
            self?.pressed(event) { key in
                let closing = [Key(.named("Esc")), Key(.char("q")), Key(.char("?")), Key(.named("Enter"))]
                if closing.contains(key) { self?.closePanels() }
            } ?? false
        }
        keyList = panel
        put(up: panel, at: nil)
    }

    /// Gives a panel's key to `take`; whether it was one, Cmd's being the
    /// menu bar's.
    private func pressed(_ event: NSEvent, _ take: (Key) -> Void) -> Bool {
        switch KeyMap.press(for: event, keys: outside.keys(), isEasy: false) {
        // It closes mission control, whatever is over it.
        case .key(Key(.char("w"), Mods(alt: true))): close()
        case .key(let key), .program(let key): take(key)
        case .text: KeyMap.keys(typing: event.characters ?? "").forEach(take)
        case .mac: return false
        }
        return true
    }

    private func put(up panel: KeyPanel, at place: NSPoint?) {
        put(panel, at: place)
        window.addChildWindow(panel, ordered: .above)
        panel.makeKey()
        // A click elsewhere in the app closes it; going to another app
        // leaves it.
        watch = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification, object: panel, queue: .main
        ) { [weak self] _ in
            DispatchQueue.main.async {
                if NSApp.isActive, panel.parent != nil, !panel.isKeyWindow { self?.closePanels() }
            }
        }
    }

    /// Beside a click, else in the middle.
    private func put(_ panel: KeyPanel, at place: NSPoint?) {
        panel.contentView.map { panel.setContentSize($0.fittingSize) }
        let (over, size) = (window.frame, panel.frame.size)
        let wanted = place.map { NSPoint(x: $0.x, y: $0.y - size.height) }
            ?? NSPoint(x: over.midX - size.width / 2, y: over.midY - size.height / 2)
        panel.setFrameOrigin(
            NSPoint(
                x: max(over.minX + 8, min(wanted.x, over.maxX - size.width - 8)),
                y: max(over.minY + 8, min(wanted.y, over.maxY - size.height - 8))))
    }

    /// Closes what is over the window, a menu with nothing picked doing what
    /// closing it does.
    private func closePanels() {
        let unpicked = closing
        defer {
            if case .action(let offer, let target)? = unpicked?.does { outside.actions.take(offer, on: target) }
        }
        watch.map(NotificationCenter.default.removeObserver)
        watch = nil
        let up = [menu?.panel, picker?.panel, keyList].compactMap { $0 }
        (menu, picker, keyList, closing) = (nil, nil, nil, nil)
        for panel in up {
            let hadKeys = panel.isKeyWindow
            panel.parent?.removeChildWindow(panel)
            panel.orderOut(nil)
            if hadKeys, isOpen { window.makeKeyAndOrderFront(nil) }
        }
    }
}
