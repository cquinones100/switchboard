import AppKit
import SwiftUI
import SwitchboardKit

/// Mission control as it stands, and what is read beside its list.
final class MissionControlModel: ObservableObject {
    @Published var control: MissionControl
    /// What is read beside the list, once it has come.
    @Published fileprivate(set) var whole: Whole?
    /// The PR's news shown as its PR, for its buttons, once it has come.
    @Published fileprivate(set) var prsNews: Core.WholeNotice?
    /// The web page beside Autopilot's board.
    @Published fileprivate(set) var page: PageView?
    /// The faces and pictures of the Slack view that have come.
    @Published fileprivate(set) var pictures: [Core.PictureId: CGImage] = [:]

    /// The chosen closed tab's last screen, or why there is none, once it has come.
    @Published fileprivate(set) var screen: Screen?

    struct Screen: Equatable {
        let of: Core.ItemId
        let reply: Core.Reply
    }

    /// The answer to an invitation on its way, which takes seconds: another
    /// sent meanwhile could reach the calendar first.
    @Published fileprivate(set) var answering: Answering?

    struct Answering: Equatable {
        let to: Core.Target
        let reply: Core.EventReply
        let connection: Int
    }

    struct Whole: Equatable {
        let of: Core.Wanted
        let reply: Core.Reply
    }

    init(_ control: MissionControl) { self.control = control }

    func screen(of item: Core.ItemId) -> Core.Reply? { screen?.of == item ? screen?.reply : nil }
    func read(of target: Core.Wanted) -> Core.Reply? { whole?.of == target ? whole?.reply : nil }
}

extension Core.Reply {
    /// Whether what was asked for may not be what it now is: its read failed,
    /// hadn't ended, or came too soon after the last, which leaves it no time.
    /// So may one read before the comment its notification is about.
    fileprivate func isOwed(_ notification: MissionControl.InboxRow?) -> Bool {
        if case .refused = self { return true }
        guard case .ticket(let whole) = self else { return false }
        let read = whole.ticket.read
        return read.reading || read.at == nil || whole.isBehind(notification)
    }
}

/// Mission control over the whole of the workspace's window, drawn from the
/// core protocol's views (boards 249, 250, 254 and 255): the server says which view to
/// open it on, and is told the one in front, a place of the workspace's to
/// come back to. Its keys are its own (`MissionControl.press`), but for the
/// workspace's `M-` ones, which go to the server, as every key does while one
/// of the server's boxes is over it.
final class MissionControlPresenter {
    /// What the rest of the app does for it.
    struct Outside {
        let send: (ToServer) -> Void
        /// What the workspace has in front, which its keys act on.
        let on: () -> On?
        let actions: Actions
        let keys: () -> KeyTable?
        let openLink: (URL) -> Void
        /// It opened or closed.
        let changed: () -> Void
    }

    private unowned let workspace: WorkspaceView
    private let outside: Outside
    let model: MissionControlModel
    let content: KeyView
    private(set) var isOpen = false
    /// The parts that came while it was closed, which it takes in as it opens:
    /// working them out and drawing them would hold up the keys typed in a pane.
    private var waiting: Core.Parts?
    private var appearance: NSKeyValueObservation?
    private var told: Viewing?
    /// What was asked for whole, as the list had it then.
    private var asked: Asked?
    /// The pictures asked for, and of which connection.
    private var askedPictures: (of: Set<Core.PictureId>, connection: Int) = ([], 0)
    private static let mostPictures = 200

    private var askedScreen: AskedScreen?

    private struct AskedScreen: Equatable {
        let item: Core.ItemId
        /// Closed again, it has another.
        let closed: Core.Millis?
        let connection: Int
    }

    private struct AskedNews: Equatable {
        let item: Core.ItemId
        let list: Core.View?
        let connection: Int
    }

    private var askedNews: AskedNews?

    private struct Asked: Equatable {
        let target: Core.Wanted
        let new: String?
        let pr: Core.Pr?
        let ticket: Core.Ticket?
        /// How the Tickets view has it, without what is open on it here.
        let itself: TicketItself?
        /// The views it is in or is made from.
        let views: [Core.View]
        let slack: Core.SlackRow?
        /// What a Slack thread's own work is found in: each tab's ticket, and
        /// the tickets and the calendar.
        let tabs: [Core.TabId: String]
        let work: [Core.View]
        /// Which connection was asked: one lost took the answer with it.
        let connection: Int
    }

    private(set) var menu: (panel: KeyPanel, model: OptionsModel)?
    private(set) var picker: (panel: KeyPanel, model: ViewsPickerModel)?
    private(set) var keyList: KeyPanel?
    /// What closing the menu with nothing picked does.
    private var closing: OptionsMenu.Option?
    /// What the open menu lists the links of, and where it was opened.
    private var linked: Core.Wanted?
    private var menuPlace: NSPoint?
    private var watch: Any?
    /// Asks again for a ticket whose last read failed or hadn't ended, or was
    /// from before the comment that is new.
    private var askingAgain: DispatchWorkItem?
    /// The server reads a ticket again once a minute at most.
    private static let again: TimeInterval = 61
    /// The address the page beside is of, and its loading, put off a moment.
    private var address: String?
    private var loading: DispatchWorkItem?
    private var pageWatch: Any?
    private static let settles = 0.25
    private static let search = "https://duckduckgo.com/?q=%s"

    /// When an option was last taken: a box that opens then is its.
    private(set) var lastTaken = Date.distantPast
    private static let widths = "mission.widths"
    private static let several = "mission.several"
    private let kept: UserDefaults

    init(
        _ outside: Outside, pictures: Pictures, over workspace: WorkspaceView, kept: UserDefaults = .standard
    ) {
        (self.outside, self.workspace, self.kept) = (outside, workspace, kept)
        let widths = kept.data(forKey: Self.widths)
            .flatMap { try? JSONDecoder().decode(MissionControl.Widths.self, from: $0) }
        model = MissionControlModel(MissionControl(widths: widths ?? MissionControl.Widths()))
        content = KeyView(typing: Typing(keys: outside.keys, on: outside.on))
        content.typing.send = { [weak self] in self?.take($0) }
        content.boxes = workspace.boxes
        content.isLent = { [weak model] in model?.page?.hasKeys == true }
        content.isPages = { [weak model] in model?.page?.hasGiven($0) == true }
        content.zoom = { [weak self] step in
            if step == .usual { self?.act(.fitMap) } else { self?.act(.zoom(step)) }
        }
        content.zooms = { [weak self] in self?.model.control.showsMap == true }
        content.fills()
        content.show(
            MissionControlView(model: model, pictures: pictures) { [weak self] in self?.act($0) },
            look: Look(theme: .dark))
        // macOS's light and dark, whatever theme the workspace has.
        appearance = NSApp.observe(\.effectiveAppearance, options: .initial) { [weak content] app, _ in
            content?.appearance = app.effectiveAppearance
        }
    }

    deinit { pageWatch.map(NSEvent.removeMonitor) }

    // MARK: Opening and closing

    func hold(_ parts: Core.Parts) {
        // One lost with its connection is never said to have ended.
        if let answering = model.answering, answering.connection != outside.actions.connections {
            model.answering = nil
        }
        guard isOpen else { return waiting = parts }
        if parts == model.control.parts { return ask() }
        change { $0.hold(parts) }
    }

    /// The keys are pressed another way (`KeyTable.current`).
    func keysChanged() {
        if isOpen { change { $0.keysChanged() } }
    }

    /// The sidebar is filtered to another repository.
    func filterChanged() {
        if isOpen { change { $0.filter(to: workspace.sidebar.repository) } }
    }

    /// Opens on a view, as the server asked.
    func open(_ viewing: Viewing) {
        told = viewing
        show(viewing)
    }

    /// Opens on a view the app chose, which the server is told of.
    func goTo(_ viewing: Viewing) {
        told = nil
        show(viewing)
    }

    private func show(_ viewing: Viewing) {
        let isOpening = !isOpen
        isOpen = true
        closePanels()
        if pageWatch == nil {
            pageWatch = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown]) {
                [weak self] in self?.pageTakes($0) == true ? nil : $0
            }
        }
        let parts = waiting
        waiting = nil
        change { control in
            if let parts { control.hold(parts) }
            control.filter(to: workspace.sidebar.repository)
            if isOpening { control.startOver() }
            control.open(viewing)
        }
        workspace.cover(with: content)
        workspace.window?.makeKeyAndOrderFront(nil)
        outside.changed()
    }

    /// Closes it for a tab, which has the keys rather than the sidebar or what is
    /// beside its panes.
    func leave() {
        guard isOpen else { return }
        close()
        workspace.leaveBeside()
    }

    /// Closes it, back to where the keys were, and says so.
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
        (isOpen, told, asked, askedNews, askedScreen) = (false, nil, nil, nil, nil)
        closePanels()
        pageWatch.map(NSEvent.removeMonitor)
        pageWatch = nil
        followPage()
        content.forgetComposed()
        workspace.uncover()
        outside.changed()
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
        followPage()
        giveKeys()
        tell()
    }

    /// Tells the server which view is in front, once it differs.
    private func tell() {
        let now = isOpen ? model.control.viewing : nil
        if now == told { return }
        told = now
        outside.send(.viewing(now))
    }

    private func ask() {
        askPictures()
        askWhole()
        askPrsNews()
        askScreen()
    }

    /// Asks for the PR's news shown, and again once the list changes: the
    /// view has the options of its first items alone.
    private func askPrsNews() {
        guard let item = model.control.prsNews else { return askedNews = nil }
        let list = model.control.parts.views[MissionControl.notifications]
        let now = AskedNews(item: item, list: list, connection: outside.actions.connections)
        if now == askedNews { return }
        askedNews = now
        outside.actions.whole(.notice(item: item)) { [weak self] reply in
            guard let self, isOpen, model.control.prsNews == item else { return }
            let news: Core.WholeNotice? = if case .notice(let news) = reply { news } else { nil }
            if news != model.prsNews { model.prsNews = news }
        }
    }

    private func askScreen() {
        guard let row = model.control.lastScreen else { return askedScreen = nil }
        let now = AskedScreen(item: row.id, closed: row.time, connection: outside.actions.connections)
        if now == askedScreen { return }
        askedScreen = now
        outside.actions.lastScreen(of: row.id) { [weak self] reply in
            guard let self, askedScreen == now else { return }
            model.screen = MissionControlModel.Screen(of: now.item, reply: reply)
        }
    }

    /// Asks for what is read beside the list, and again once the list has it
    /// another way.
    private func askWhole() {
        guard let target = model.control.reading else { return asked = nil }
        // It has nothing newer until its item is back.
        if asked?.target == target, model.control.isMissing { return }
        // A routine or a tab's use is in its item, with nothing more to ask for.
        if case .offers = target { return asked = nil }
        let (parts, notification) = (model.control.parts, model.control.notification)
        let front = parts.views[model.control.front]
        var (pr, ticket, itself, views): (Core.Pr?, Core.Ticket?, TicketItself?, [Core.View?]) = (nil, nil, nil, [])
        if case .pr(let id) = target { pr = parts.prs[id] }
        if case .ticket(let id) = target {
            (ticket, views) = (parts.tickets[id], [front])
            // The Tickets view says when each last changed, so another's
            // change is no reason to read it again.
            if model.control.front == MissionControl.tickets {
                let item = front?.groups.flatMap(\.items).first { $0.ticket == id }
                (itself, views) = (item.map(TicketItself.init), [])
            }
        }
        switch target {
        case .checkLog, .process, .note: views = [front]
        // A message's thread is as the Slack view has it.
        case .notice: views = [front, parts.views["slack"]]
        default: break
        }
        let isSlack = if case .slackThread = target { true } else { false }
        let now = Asked(
            target: target, new: notification?.news.comment, pr: pr, ticket: ticket, itself: itself, views: views.compactMap { $0 },
            slack: isSlack ? model.control.chosen(in: MissionControl.slack)?.slack : nil,
            tabs: isSlack ? parts.tabs.mapValues { "\($0.ticket.map { "\($0)" } ?? "") \($0.name)" } : [:],
            work: isSlack ? ["tickets", "calendar"].compactMap { parts.views[$0] } : [], connection: outside.actions.connections)
        if now == asked { return }
        asked = now
        askingAgain?.cancel()
        outside.actions.whole(target) { [weak self] reply in
            guard let self, isOpen, model.control.reading == target else { return }
            let whole = MissionControlModel.Whole(of: target, reply: reply)
            if whole != model.whole { model.whole = whole }
            askPictures()
            addLinks()
            if case .ticket = target, reply.isOwed(notification) { askAgain(now, after: Self.again) }
            // The server reads a thread only as it is asked for: again soon
            // while it does, and later for one that failed or has gone on.
            // The tickets it names come and change of themselves too.
            if case .notice(let notice) = reply, notice.thread != nil || !notice.tickets.isEmpty {
                askAgain(now, after: notice.reading ? 1 : 30)
            }
        }
    }

    /// Asks once for each face and picture of Slack's shown that hasn't
    /// come, letting go of those it no longer does once there are many.
    private func askPictures() {
        let control = model.control
        let rows = control.showsSlack ? control.sections(of: MissionControl.slack).flatMap(\.rows).compactMap(\.slack) : []
        var shown = Set(rows.flatMap { [$0.section.person?.photo, $0.by.photo] + $0.people.map(\.photo) }.compactMap { $0 })
        let thread: Core.SlackThread? =
            switch model.whole?.reply {
            case .slackThread(let thread): thread
            case .notice(let notice): notice.thread
            default: nil
            }
        if let thread {
            shown.formUnion(thread.messages.flatMap { [$0.by.photo] + $0.files.map(\.picture) }.compactMap { $0 })
        }
        if shown.isEmpty { return }
        let connection = outside.actions.connections
        if askedPictures.connection != connection { askedPictures = ([], connection) }
        if model.pictures.count > Self.mostPictures {
            model.pictures = model.pictures.filter { shown.contains($0.key) }
            askedPictures.of.formIntersection(shown)
        }
        for id in shown where model.pictures[id] == nil && askedPictures.of.insert(id).inserted {
            outside.actions.whole(.picture(id)) { [weak self] reply in
                guard case .picture(_, _, let data) = reply else {
                    self?.askedPictures.of.remove(id)
                    return
                }
                DispatchQueue.global(qos: .userInitiated).async {
                    guard let picture = Pictures.thumbnail(ofBase64: data) else { return }
                    DispatchQueue.main.async { self?.model.pictures[id] = picture }
                }
            }
        }
    }

    /// Whether the screen is locked, or nothing was typed or clicked for as
    /// long as the server takes for being away (`AWAY_MS`).
    private static var isAway: Bool {
        let session = CGSessionCopyCurrentDictionary() as? [String: Any]
        if session?["CGSSessionScreenIsLocked"] as? Bool == true { return true }
        guard let any = CGEventType(rawValue: ~0) else { return false }
        return CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: any) >= 10 * 60
    }

    /// Asks again for what was asked for, unless something else has been since.
    private func askAgain(_ was: Asked, after seconds: TimeInterval) {
        askingAgain?.cancel()
        let again = DispatchWorkItem { [weak self] in
            guard let self, isOpen, asked == was else { return }
            // As the server's lookups pause.
            let pauses = model.control.parts.settings["pause_when_away"] != .on(false)
            if pauses, Self.isAway { return askAgain(was, after: Self.again) }
            asked = nil
            ask()
        }
        askingAgain = again
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: again)
    }

    // MARK: The web page beside

    /// Puts the chosen item's page beside the board. One gone past on the way
    /// to another isn't loaded.
    private func followPage() {
        let wanted = isOpen ? model.control.page : nil
        if wanted == address { return }
        address = wanted
        loading?.cancel()
        if model.page?.hasKeys == true {
            workspace.window?.makeFirstResponder(content)
            // What is typed on isn't for the next item's page.
            model.control.give(keysTo: .list)
        }
        if model.page != nil { model.page = nil }
        guard let wanted else { return }
        let load = DispatchWorkItem { [weak self] in
            guard let self, address == wanted else { return }
            let page = page()
            page.go(to: wanted)
            model.page = page
        }
        loading = load
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.settles, execute: load)
    }

    private func page() -> PageView {
        PageView(
            pane: nil, pasteboard: workspace.pasteboard, zooms: workspace.zooms,
            moved: { [weak self] in self?.outside.actions.went(to: $0) },
            typed: { [weak self] in
                guard let self else { return }
                var search = Self.search
                if case .text(let its) = model.control.parts.settings["browser_search"], !its.allSatisfy(\.isWhitespace) { search = its }
                do throws(PageAddress.Refusal) {
                    model.page?.go(to: try PageAddress.typed($0, search: search))
                } catch {
                    outside.actions.say(error.why, isWrong: true)
                }
            },
            openLink: { [weak self] link, _ in self?.outside.openLink(link) }, isClosable: false,
            close: { [weak self] in self?.change { $0.give(keysTo: .list) } })
    }

    /// Gives the keys to the page while it is what has them, and takes them
    /// back.
    private func giveKeys() {
        guard isOpen, let window = workspace.window, content.window === window else { return }
        if model.control.focus == .beside, let page = model.page {
            if page.window === window, !page.hasKeys { page.takeKeys() }
        } else if model.page?.hasKeys == true || window.firstResponder === window {
            window.makeFirstResponder(content)
        }
    }

    /// What is typed or clicked while the page beside is shown. The page has
    /// its keys but for the `M-` ones the workspace takes from any page, and
    /// `C-w` with the key after it.
    func pageTakes(_ event: NSEvent) -> Bool {
        guard isOpen, let page = model.page, let window = workspace.window, event.window === window else { return false }
        guard event.type == .keyDown else {
            let isOnPage = window.contentView?.hitTest(event.locationInWindow)?.isDescendant(of: page) == true
            if isOnPage { page.clicked() }
            let hasFocus = model.control.focus == .beside
            if isOnPage != hasFocus { change { $0.give(keysTo: isOnPage ? .beside : .list) } }
            return false
        }
        guard page.hasKeys, !page.hasGiven(event) else { return false }
        let pressed = content.typing.press(of: event)
        var key: Key?
        if case .key(let its) = pressed { key = its }
        if let boxes = workspace.boxes, boxes.isBlocking, pressed != .mac {
            if !boxes.passesKeys {
                content.keyDown(with: event)
                return true
            }
            (key ?? KeyMap.keys(typing: event.characters ?? "").first).map { tellBoxes(.key($0, on: outside.on())) }
        }
        let wasChoosing = model.control.isChoosingPane
        if wasChoosing, pressed != .mac {
            var isTaken = false
            let typed = key ?? KeyMap.keys(typing: event.characters ?? "").first
            change { isTaken = $0.pressAfterChoosing(inPage: typed) }
            if isTaken { return true }
        }
        let isOurs = key.map {
            // The second of two is the page's.
            !wasChoosing && $0.normalized == Key(.char("w"), Mods(ctrl: true))
                || $0.mods.alt && outside.keys()?.takesFromPage($0) != false
        } ?? false
        let isBound = key.map { outside.keys()?.isBoundAsPressed($0) == true } ?? false
        if page.takes(event, pressed, isWorkspaces: isOurs, isBound: isBound) { return true }
        if isOurs { key.map(press) }
        return isOurs
    }

    /// Goes to an item a card waits on: the tab working it, else its plan, by
    /// the option of the card's menu that opens it.
    private func follow(_ at: Int, of row: String) {
        let items = model.control.parts.views[MissionControl.autopilot]?.groups.flatMap(\.items)
        guard let item = items?.first(where: { $0.id == row }), let after = item.work?.after, after.indices.contains(at)
        else { return }
        let on = after[at]
        if let tab = on.tab, model.control.parts.tabs[tab] != nil { return go(to: tab) }
        let opens = item.offers.first { offer in
            offer.action == "open-note" && on.plan != nil && offer.choices["note"]?.first?.value == on.plan
        }
        guard let opens else {
            return outside.actions.say("No tab is working that item and it has no plan to open.", isWrong: false)
        }
        lastTaken = .now
        outside.actions.take(opens, on: .item(view: MissionControl.autopilot, item: item.id))
    }

    /// Has a box that passes its keys on see one too, which closes a tip; an
    /// `M-` key goes to the server by itself.
    private func tellBoxes(_ sent: ToServer) {
        if case .key(let key, _) = sent, key.mods.alt { return }
        outside.send(sent)
    }

    private func take(_ sent: ToServer) {
        if let boxes = workspace.boxes, boxes.isBlocking {
            if !boxes.passesKeys { return outside.send(sent) }
            tellBoxes(sent)
        }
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
        perform(effect)
    }

    private func perform(_ effect: MissionControl.Effect?) {
        switch effect {
        case .close: close()
        case .send(let key):
            workspace.willSend(key)
            outside.send(.key(key, on: outside.on()))
        case .itemMenu: openItemMenu(at: nil)
        case .viewMenu: openViewMenu(at: nil)
        case .say(let words): outside.actions.say(words.withMacKeys, isWrong: false)
        case .scrollPage(let lines): model.page?.scroll(lines: lines)
        case .scrollPageHalf(let way): model.page?.scrollHalf(way)
        case .keys: openKeyList()
        case .take(let offer, let target):
            lastTaken = .now
            take(offer, on: target)
        case .takeFromMenu(let act, let view):
            outside.actions.offers(on: [.view(view)]) { [weak self] offered in
                for case .action(let offer, let target) in offered.map(\.does) where offer.does(act) {
                    self?.perform(.take(offer, on: target))
                    return
                }
                self?.outside.actions.say(Actions.notAnswering, isWrong: true)
            }
        case nil: break
        }
    }

    func act(_ act: MissionControlView.Act) {
        switch act {
        case .show(let view): change { $0.show(view) }
        case .press(let row, let view):
            let isChosen = model.control.front == view && model.control.chosen(in: view)?.id == row
            change { $0.press(row, in: view) }
            if isChosen { openMenu(ofChosenAt: NSEvent.mouseLocation) }
        case .choose(let row, let view): change { $0.press(row, in: view) }
        case .rowMenu(let row, let view):
            change { $0.press(row, in: view) }
            openMenu(ofChosenAt: NSEvent.mouseLocation)
        case .itemMenu: openItemMenu(at: NSEvent.mouseLocation)
        case .newestMenu(let newest):
            open(OptionsMenu(newest.title), at: NSEvent.mouseLocation, [], on: [newest.target]) { _ in true }
        case .take(let acts, let row):
            change { $0.press(row, in: MissionControl.routines) }
            perform(model.control.take(acts, of: row))
        case .usage(let isWeek): change { $0.showUsage(ofWeek: isWeek) }
        case .sort(let column): change { $0.sort.press(column) }
        case .fold(let tab): change { $0.fold(tab) }
        case .offer(let offer, let target): perform(.take(offer, on: target))
        case .newRoutine: perform(MissionControl.newRoutine)
        case .section(let title): change { $0.press(section: title) }
        case .usual: doUsual()
        case .slackSection(let id): change { $0.press(slackSection: id) }
        case .sectionMenu(let id):
            change { $0.press(slackSection: id) }
            openViewMenu(at: NSEvent.mouseLocation)
        case .slackReply:
            change { $0.give(keysTo: .reply) }
            perform(model.control.takeReply())
        case .play(let file):
            change { $0.give(keysTo: .beside) }
            perform(model.control.play(file: file))
        case .viewMenu(let view):
            change { $0.show(view) }
            openViewMenu(at: NSEvent.mouseLocation)
        case .filter: change { $0.startFilter() }
        case .read: change { $0.give(keysTo: .beside) }
        case .scroll(let lines): change { $0.scrollBeside(by: lines) }
        case .startAt(let line): change { $0.startBeside(at: line) }
        case .fits(let last, let rows): change { $0.besideFits(last: last, rows: rows) }
        case .rows(let count): change { $0.shownRows = count }
        case .views(let width): change { $0.resizeViews(to: width) }
        case .list(let width): change { $0.resizeList(to: width) }
        case .mostBeside(let width): change { $0.mostBeside = width }
        case .open(let url): outside.openLink(url)
        case .blocker(let row, let at):
            change { $0.press(row, in: MissionControl.autopilot) }
            follow(at, of: row)
        case .pagePlaced: giveKeys()
        case .day(let day): change { $0.choose(day: day) }
        case .month(let by): change { $0.moveMonth(by) }
        case .goTo(let tab): go(to: tab)
        case .changeReminder: takeOfItem("remind-about-tab")
        case .category(let option): change { $0.press(category: option) }
        case .flip(let option):
            change { $0.press(option, in: MissionControl.settings) }
            takeOffer("change-setting", on: .item(view: MissionControl.settings, item: option))
        case .change(let option):
            change { $0.press(option, in: MissionControl.settings) }
            openItemMenu(at: NSEvent.mouseLocation)
        case .node(let id):
            let isChosen = model.control.chosenNode?.id == id
            change { $0.press(node: id) }
            if isChosen { openItemMenu(at: NSEvent.mouseLocation) }
        case .nodeMenu(let id):
            change { $0.press(node: id) }
            openItemMenu(at: NSEvent.mouseLocation)
        case .offered(let offer):
            guard let row = model.control.chosen(in: model.control.front) else { return }
            perform(.take(offer, on: row.target))
        case .merged(let repository): change { $0.toggleMerged(of: repository) }
        case .zoom(let step): change { $0.zoomMap(step) }
        case .pinch(let by, let point): change { $0.pinchMap(by, at: point) }
        case .pan(let by): change { $0.panMap(by) }
        case .fitMap: change { $0.fitMap() }
        case .mapWindow(let size): change { $0.mapWindow(is: size) }
        case .remindOnDay: takeOffer("act-on-view", on: .view(MissionControl.reminders))
        case .calendarDay(let by): moveCalendar(by: by)
        case .calendarToday: change { $0.showToday() }
        case .option(let name, let choice): takeOfEvent(name, choice)
        case .reply(let reply): if let answer = reply.answer { takeOfEvent(Self.answer, answer) }
        }
    }

    private func moveCalendar(by days: Int) {
        var effect: MissionControl.Effect?
        change { effect = $0.moveCalendar(by: days) }
        perform(effect)
    }

    private static let answer = "answer-invitation"

    /// Takes what a menu or a click chose. One answer to an invitation is given
    /// at a time, wherever it is chosen.
    private func take(_ offer: Core.Offer, on target: Core.Target) {
        let given = offer.choices.values.first?.first?.value
        let replies: [Core.EventReply] = [.going, .maybe, .notGoing]
        guard offer.action == Self.answer, let reply = replies.first(where: { $0.answer == given })
        else { return outside.actions.take(offer, on: target) }
        if model.answering != nil { return outside.actions.say("Your last answer is still on its way.", isWrong: true) }
        model.answering = .init(to: target, reply: reply, connection: outside.actions.connections)
        outside.actions.take(offer, on: target) { [weak self] isDone in
            // The view that says it given comes up to a second later.
            DispatchQueue.main.asyncAfter(deadline: .now() + (isDone ? 1.5 : 0)) { self?.model.answering = nil }
        }
    }

    /// Does one of the chosen item's options.
    private func takeOfItem(_ action: String, _ choice: String? = nil) {
        guard let row = model.control.chosen(in: model.control.front) else { return }
        takeOffer(action, choice, on: row.target)
    }

    /// Does one of the options of the event shown, the chosen item or what the
    /// chosen notification is about.
    private func takeOfEvent(_ action: String, _ choice: String) {
        guard let row = model.control.chosen(in: model.control.front) else { return }
        // The notification's own menu, which says what it led to, has the
        // event as it was when it came: what it lacks is the event's own.
        let event = model.control.meeting(chosenIn: model.control.listing(of: model.control.front))?.event
        takeOffer(
            action, choice, on: row.shown,
            orElse: event.map { .item(view: MissionControl.calendar, item: $0.item) })
    }

    /// Does one of a menu's options from a button of its own, told from another
    /// of its name by its choice.
    private func takeOffer(
        _ action: String, _ choice: String? = nil, on target: Core.Target, orElse other: Core.Target? = nil
    ) {
        outside.actions.offers(on: [target, other].compactMap { $0 }) { [weak self] options in
            for case .action(let offer, let target) in options.map(\.does) where offer.action == action {
                if let choice, !offer.choices.values.contains(where: { $0.first?.value == choice }) { continue }
                self?.lastTaken = .now
                self?.take(offer, on: target)
                return
            }
            let why = options.isEmpty ? Actions.notAnswering : "That can't be done now."
            self?.outside.actions.say(why, isWrong: true)
        }
    }

    /// What the menu of what is chosen does first.
    private func doUsual() {
        guard let row = model.control.chosen(in: model.control.front) else { return }
        if row.reopens?.kind == .mergedWorktrees { return change { $0.foldMerged() } }
        guard let offer = row.usual else { return openItemMenu(at: NSEvent.mouseLocation) }
        lastTaken = .now
        outside.actions.take(offer, on: row.target)
    }

    // MARK: Its menus

    /// What Return does to the chosen row, its menu beside the click.
    private func openMenu(ofChosenAt place: NSPoint) {
        switch model.control.effectOfChosen {
        case .itemMenu: openItemMenu(at: place)
        case let effect: perform(effect)
        }
    }

    private func openItemMenu(at place: NSPoint?) {
        let control = model.control
        guard let row = control.chosen(in: control.front) else { return }
        if let why = row.notHere { return outside.actions.say(why, isWrong: false) }
        var first: [OptionsMenu.Option] = []
        var targets = [row.target]
        if let repository = row.work?.repository, row.work?.item == nil, let words = control.mergedWords(of: repository) {
            first = [OptionsMenu.Option(words, .merged(repository.key))]
        }
        if case .tab(let id) = row.target, let tab = control.parts.tabs[id] {
            first = [OptionsMenu.Option("Go to the tab", .goTo(id))]
            let asked = control.parts.prompts.values.filter { tab.panes.contains($0.pane) }
            targets = asked.sorted { $0.pane < $1.pane }.map { .prompt($0.id) } + targets
            targets += tab.panes.map(Core.Target.pane)
        }
        if row.reopens?.kind == .mergedWorktrees {
            first = [OptionsMenu.Option(control.listsMerged ? "Hide them" : "Show them", .foldMerged)]
        }
        open(OptionsMenu(row.title), at: place, first, on: targets.filter { $0 != .nothing }) { option in
            if case .action(let offer, _) = option.does, row.ci?.has(offer) == false { return false }
            // Of a pane only what its Claude is told: the rest is the pane's.
            guard case .action(_, on: .pane) = option.does else { return true }
            return OptionsMenu.isTold(option)
        }
        linked = control.reading
        addLinks()
    }

    /// Gives the chosen ticket's menu the links of the ticket, which may be
    /// read only once the menu is open.
    private func addLinks() {
        guard let (panel, options) = menu, let linked, case .ticket(let whole)? = model.read(of: linked) else { return }
        let links = WorkPage(whole, now: .now).rows.compactMap { row in
            row.url.flatMap(WebLink.url).map { OptionsMenu.Option("Open \(row.words)", .link($0)) }
        }
        options.menu.link(links)
        put(panel, at: menuPlace)
    }

    private func openViewMenu(at place: NSPoint?) {
        let control = model.control
        let (view, title) = (control.front, control.title(of: control.front))
        let isTabs = view == MissionControl.tabs
        var last = [OptionsMenu.Option("Several views at once…", .several)]
        // The Work map has none.
        if view != MissionControl.settings, view != MissionControl.workMap, control.parts.views["settings"] != nil {
            last.append(OptionsMenu.Option("This view's settings", .settings))
        }
        if control.showsMonth { last.insert(OptionsMenu.Option("Go to today", .today), at: 0) }
        let isOfTabs = isTabs || view == MissionControl.workMap
        if isOfTabs {
            last.insert(OptionsMenu.Option("Go to the next tab that needs you", .nextNeedy), at: 0)
        }
        var first =
            view == MissionControl.resources
            ? control.sort.options : view == MissionControl.reopen ? control.reopenOptions : []
        if view == MissionControl.usage {
            let isWeek = control.isUsageOfWeek
            first = [OptionsMenu.Option(isWeek ? "Show today" : "Show this week", .usage(ofWeek: !isWeek))]
        }
        if view == MissionControl.calendar, control.calendarDays != nil {
            first = [
                .init("Go to today", .today), .init("The day before", .calendarDay(by: -1)),
                .init("The day after", .calendarDay(by: 1)),
            ]
        }
        open(OptionsMenu(title), at: place, first, on: [isTabs ? .nothing : .view(view)], then: last) { option in
            guard case .action(let offer, _) = option.does else { return true }
            // The server's own way to the next tab that needs you.
            if isOfTabs, offer.action == "press-key" { return false }
            guard isTabs else { return true }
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
        menuPlace = place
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
                if case .action(let offer, let target)? = whenClosed?.does { take(offer, on: target) }
                return
            }
            closing = whenClosed
            let outcome = options.menu.hold(first + offered.filter(keep) + last)
            addLinks()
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
        // The server does what closing the menu does as it takes an option of
        // its own, but knows nothing of a link.
        if case .take(let option) = outcome {
            if case .link = option.does {} else { closing = nil }
        }
        closePanels()
        guard case .take(let option) = outcome else { return }
        switch option.does {
        case .action(let offer, let target):
            lastTaken = .now
            take(offer, on: target)
        case .goTo(let tab): go(to: tab)
        case .nextNeedy:
            // The server's walk, as its key's: the flagged tabs, those whose
            // build fails and the notifications come after.
            leave()
            outside.send(.run("next-needs-you", on: outside.on()))
        case .several: openPicker()
        case .today: change { $0.showsMonth ? $0.chooseToday() : $0.showToday() }
        case .calendarDay(let by): moveCalendar(by: by)
        case .merged(let repository): change { $0.toggleMerged(of: repository) }
        case .link(let url): outside.openLink(url)
        case .usage(let isWeek): change { $0.showUsage(ofWeek: isWeek) }
        case .sort(let sort): change { $0.sort = sort }
        case .reopenOnly(let kind): change { $0.showReopen(only: kind) }
        case .foldMerged: change { $0.foldMerged() }
        // Only the sidebar's menus answer and list the repositories.
        case .answer, .repository: break
        case .settings:
            let title = model.control.title(of: model.control.front)
            change { $0.show("settings", filteredBy: title) }
        }
    }

    private func go(to tab: Core.TabId) {
        leave()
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
        let held = event.modifierFlags.intersection([.command, .option, .control, .shift])
        let isCommandW = held == .command && event.charactersIgnoringModifiers == "w"
        switch KeyMap.press(for: event, keys: outside.keys(), isEasy: false) {
        case .mac where isCommandW: close()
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
        workspace.window?.addChildWindow(panel, ordered: .above)
        panel.makeKey()
        watch = panel.watchClicksElsewhere { [weak self] in self?.closePanels() }
    }

    private func put(_ panel: KeyPanel, at place: NSPoint?) {
        if let window = workspace.window { panel.place(over: window, at: place) }
    }

    /// Closes what is over the window, a menu with nothing picked doing what
    /// closing it does.
    private func closePanels() {
        let unpicked = closing
        defer {
            if case .action(let offer, let target)? = unpicked?.does { take(offer, on: target) }
        }
        watch.map(NotificationCenter.default.removeObserver)
        watch = nil
        let up = [menu?.panel, picker?.panel, keyList].compactMap { $0 }
        (menu, picker, keyList, closing, linked) = (nil, nil, nil, nil, nil)
        for panel in up {
            let hadKeys = panel.isKeyWindow
            panel.parent?.removeChildWindow(panel)
            panel.orderOut(nil)
            if hadKeys { workspace.window?.makeKeyAndOrderFront(nil) }
        }
    }
}
