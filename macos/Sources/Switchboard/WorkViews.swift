import AppKit
import SwiftUI
import SwitchboardKit

/// One tab's view of its PR or its ticket while it is open.
final class WorkModel: ObservableObject {
    @Published var view: WorkView
    @Published var hasKeys = false
    /// The pictures in its text the server has sent.
    @Published var pictures: [Mission.Diagram] = []
    /// The place to bring into sight, counted so the same one is again.
    @Published private(set) var wanted: (id: String, times: Int) = ("", 0)

    init(_ view: WorkView) { self.view = view }

    func show(_ place: String) { wanted = (place, wanted.times + 1) }
}

/// The app's own views of the tabs' PRs and tickets, over the workspace where
/// a pane of the app's arranging is: opened and closed as the server says
/// (src/mux/native/views.rs), beside the pane they are by or over it, read
/// whole over the core protocol, again as what they show changes, and worked
/// by keys of their own.
final class WorkViews {
    private final class Open {
        let model: WorkModel
        let host: KeyView
        /// Where it is now, and as the server was last told.
        var stands: AppView { didSet { if stands.covers { stands.keys = true } } }
        var told: AppView
        /// Whether it goes over its pane however wide that is.
        var isOver: Bool
        /// What the server was last told its menu can do.
        var offers: [String]?
        /// When it was last left for something else, and whether what it
        /// shows has changed since.
        var left: Date?
        var isBehind = false
        /// The pictures asked for, and when, the diagrams for a light workspace
        /// or a dark one.
        var asked: [String: Date] = [:]
        var isLight: Bool?

        init(_ view: AppView, _ typing: Typing) {
            model = WorkModel(WorkView(view.shown))
            (stands, told, isOver) = (view, view, view.covers)
            host = KeyView(typing: typing, takesKeys: false)
            host.fills()
            host.isHidden = true
            host.wantsLayer = true
            host.layer?.cornerRadius = Scale.corner
            host.layer?.masksToBounds = true
        }
    }

    /// The narrowest it and its pane are beside each other.
    private static let leastBeside = 320.0

    /// How long away has it read again as it comes back (`follow::STALE`).
    static let stale: TimeInterval = 5 * 60
    /// How long a link's picture asked for may take before it is asked for again.
    static let late: TimeInterval = 60
    /// How far a line's key scrolls.
    private static let line = 2.5 * Scale.textLine

    typealias Answer = (Result<WorkView.Whole, CoreClient.Refusal>) -> Void
    /// Asks for what one shows, and for that to be read again.
    var whole: (Core.Target, @escaping Answer) -> Void = { _, _ in }
    var readAgain: (Core.Target) -> Void = { _ in }
    /// One was closed by its own key or button, or clicked.
    var closed: () -> Void = {}
    var pressed: () -> Void = {}
    var now: () -> Date = { .now }
    var isAppInFront = true { didSet { if isAppInFront != oldValue { look() } } }

    private unowned let workspace: NSView
    private let typing: Typing
    private let pictures: Pictures
    private let openLink: (URL) -> Void
    private var open: [Int: Open] = [:]
    /// The tab whose view is in sight.
    private var front: Int?

    init(over workspace: NSView, typing: Typing, pictures: Pictures, openLink: @escaping (URL) -> Void) {
        (self.workspace, self.typing, self.pictures, self.openLink) = (workspace, typing, pictures, openLink)
    }

    func model(in tab: Int) -> WorkModel? { open[tab]?.model }

    // MARK: What the server says

    func show(_ view: AppView?, in tab: Int) {
        guard let view else { return close(tab) }
        let shown = view.shown
        if let its = open[tab], its.stands.over == view.over {
            its.stands = AppView(shown, over: view.over, covers: its.stands.covers, keys: view.keys)
            its.told = view
            its.isOver = view.covers
            if its.model.view.shown.target != shown.target {
                // The server stops getting the last one's, and lets them go.
                (its.asked, its.model.pictures) = ([:], [])
            }
            its.model.view.show(shown)
            // The server's view is another, which has none yet.
            its.offers = nil
        } else {
            close(tab)
            open[tab] = Open(view, typing)
        }
        read(tab)
    }

    func run(_ offer: String, in tab: Int) {
        if let offer = WorkView.Offer(rawValue: offer) { perform([.offer(offer)], in: tab) }
    }

    /// What one of them shows has changed, or may have in any. One out of
    /// sight is read as it is next looked at.
    func changed(_ target: Core.Target?) {
        for (tab, its) in open where target == nil || its.model.view.shown.target == target {
            if isLookedAt(tab) { read(tab) } else { its.isBehind = true }
        }
    }

    private func isLookedAt(_ tab: Int) -> Bool { tab == front && isAppInFront }

    func clear() { open.keys.forEach(close) }

    private func close(_ tab: Int) {
        guard let its = open.removeValue(forKey: tab) else { return }
        // A text selected in it had the keys.
        if holds(its.host) { workspace.window?.makeFirstResponder(workspace) }
        its.host.removeFromSuperview()
        if front == tab { front = nil }
    }

    private func read(_ tab: Int) {
        guard let its = open[tab] else { return }
        its.isBehind = false
        let target = its.model.view.shown.target
        whole(target) { [weak self, weak its] answer in
            guard let self, let its, its.model.view.shown.target == target else { return }
            switch answer {
            case .success(let whole): its.model.view.take(whole)
            case .failure(let refusal): its.model.view.fail(refusal.why)
            }
            offer(its, in: tab)
            ask(its, in: tab)
        }
    }

    /// Asks for the pictures of what it shows that it hasn't asked for, or
    /// that never came, as when their host didn't answer.
    private func ask(_ its: Open, in tab: Int) {
        guard let (diagrams, links) = its.model.view.page(at: now())?.pictures else { return }
        let (now, had) = (now(), Set(its.model.pictures.map(\.source)))
        let isNew = { (of: String, late: TimeInterval) in
            if let last = its.asked[of], had.contains(of) || now.timeIntervalSince(last) < late { return false }
            its.asked[of] = now
            return true
        }
        // A diagram that can't be drawn is said to be, and each is a run of
        // Chrome that may wait for others, so none is asked for twice.
        let drawn = diagrams.filter { isNew($0, .infinity) }
        let fetched = links.filter { isNew($0, Self.late) }
        if drawn.isEmpty && fetched.isEmpty { return }
        typing.send(.view(tab: tab, .pictures(diagrams: drawn, links: fetched)))
    }

    /// The server is another build, which knows nothing of what the last was
    /// asked, nor what the views say: they are read again.
    func serverIsNew() {
        open.values.forEach { $0.asked = [:] }
        changed(nil)
    }

    func drew(_ of: String, _ key: UInt64?, in tab: Int) {
        guard let model = open[tab]?.model else { return }
        model.pictures.removeAll { $0.source == of }
        if let key { model.pictures.append(Mission.Diagram(source: of, key: key)) }
    }

    private func offer(_ its: Open, in tab: Int) {
        let offers = its.model.view.offers.map(\.rawValue)
        if offers == its.offers { return }
        its.offers = offers
        typing.send(.view(tab: tab, .offers(offers)))
    }

    // MARK: Where it is

    func stands(in tab: Int?) -> AppView? { tab.flatMap { open[$0]?.stands } }

    /// Gives it the keys, or the pane it is beside.
    func give(keys: Bool, in tab: Int) { open[tab]?.stands.keys = keys }

    /// Brings a pane it is by into sight, with the keys.
    func reveal(_ pane: Core.PaneId) {
        for (tab, its) in open where its.stands.over == pane {
            if its.stands.covers { perform([.close], in: tab) } else { its.stands.keys = false }
        }
    }

    /// Where a tab's goes, making room for it beside its pane: over the pane
    /// when little would be left of either, and nowhere while that is out of
    /// sight.
    func room(in tab: Int, _ places: inout [Core.PaneId: CGRect]) -> CGRect? {
        guard let its = open[tab], let whole = places[its.stands.over] else { return nil }
        let half = ((whole.width - Arrangement.gap) / 2).rounded()
        let covers = its.isOver || half < Self.leastBeside
        if its.stands.covers != covers { its.stands.covers = covers }
        if covers { return whole }
        places[its.stands.over] = CGRect(x: whole.minX, y: whole.minY, width: half, height: whole.height)
        return CGRect(x: whole.maxX - half, y: whole.minY, width: half, height: whole.height)
    }

    /// Tells the server how each is now, before anything is typed there.
    func sayStands() {
        for (tab, its) in open where its.stands != its.told {
            its.told = its.stands
            typing.send(.view(tab: tab, .stands(covers: its.stands.covers, keys: its.stands.keys)))
        }
    }

    /// Puts a tab's in its place, the others out of sight.
    func place(_ area: NSRect?, in tab: Int?, hasKeys: Bool, look: Look) {
        for (its, one) in open where its != tab || area == nil { one.host.isHidden = true }
        if let area, let tab, let its = open[tab] {
            if its.host.superview == nil {
                // Under the boxes.
                workspace.addSubview(its.host, positioned: .below, relativeTo: nil)
            }
            if its.isLight != look.theme.isLight {
                // A diagram is drawn in the workspace's colors.
                if its.isLight != nil {
                    let drawn = its.model.view.page(at: now())?.pictures.diagrams ?? []
                    drawn.forEach { its.asked[$0] = nil }
                    ask(its, in: tab)
                }
                its.isLight = look.theme.isLight
            }
            if its.model.hasKeys != hasKeys { its.model.hasKeys = hasKeys }
            its.host.show(
                WorkPageView(
                    model: its.model, pictures: pictures,
                    change: { [weak self] in self?.change(tab, $0) },
                    do: { [weak self] in self?.perform([$0], in: tab) },
                    click: { [weak self] in self?.click($0, in: tab) }), look: look)
            its.host.frame = area
            its.host.isHidden = false
            front = tab
        } else {
            front = nil
        }
        self.look()
    }

    /// Reads one again that comes back after long enough away.
    private func look() {
        for (tab, its) in open {
            if !isLookedAt(tab) {
                its.left = its.left ?? now()
            } else if let left = its.left {
                its.left = nil
                if its.isBehind || now().timeIntervalSince(left) >= Self.stale { read(tab) }
            }
        }
    }

    // MARK: Its keys and the mouse

    /// Whether what is typed goes in its search.
    var isTyping: Bool { front.flatMap { open[$0] }?.model.view.typing != nil }

    func press(_ key: Key) {
        guard let front else { return }
        change(front) { $0.press(key) }
    }

    func paste(_ text: String) {
        if let front { open[front]?.model.view.paste(text) }
    }

    private func change(_ tab: Int, _ act: (inout WorkView) -> [WorkView.Do]) {
        guard let its = open[tab] else { return }
        perform(act(&its.model.view), in: tab)
    }

    /// Its menu opens beside the mouse.
    private func click(_ id: String, in tab: Int) {
        guard let its = open[tab] else { return }
        let at = NSApp.currentEvent.map { its.host.convert($0.locationInWindow, from: nil) }
        change(tab) { $0.act(on: id, at: at) }
    }

    /// A press on it gives it the keys on its way, and a key pressed with a
    /// text in it selected is the workspace's, as every key is.
    func sees(_ event: NSEvent) {
        guard let front, let its = open[front], let window = workspace.window, event.window === window
        else { return }
        if event.type == .keyDown {
            if holds(its.host), typing.press(of: event) != .mac { window.makeFirstResponder(workspace) }
            return
        }
        let hit = window.contentView?.hitTest(event.locationInWindow)
        if hit?.isDescendant(of: its.host) == true, !its.model.hasKeys {
            pressed()
        }
    }

    /// Shows what an input method is composing in the search, and where.
    func compose(_ text: String) { search?.lent = text }
    var composedRect: NSRect? { search.map { workspace.convert($0.lentRect, from: $0) } }

    private var search: KeyView? {
        front.flatMap { open[$0] }.flatMap { $0.model.hasKeys && $0.model.view.typing != nil ? $0.host : nil }
    }

    private func holds(_ host: NSView) -> Bool {
        (host.window?.firstResponder as? NSView)?.isDescendant(of: host) == true
    }

    func perform(_ all: [WorkView.Do], in tab: Int) {
        guard let its = open[tab] else { return }
        let view = its.model.view
        for one in all {
            switch one {
            case .offer(.open): open(view.page(at: now())?.url)
            case .offer(.again): readAgain(view.shown.target)
            case .offer(let offer): typing.send(.run("\(view.shown.command)-\(offer.rawValue)", on: typing.on()))
            case .open(let url): open(url)
            case .copy(let text):
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
            case .find(let step): change(tab) { $0.find(step) }
            case .close:
                close(tab)
                typing.send(.view(tab: tab, .closed))
                closed()
            case .scroll(let by): scroll(its.host, by)
            case .show(let place): its.model.show(place)
            }
        }
    }

    private func open(_ url: String?) {
        // Only a web address, a mail's being a draft its writer filled in.
        guard let url = url.flatMap(WebLink.url), url.scheme?.lowercased() != "mailto" else { return }
        openLink(url)
    }

    /// Scrolls the conversation, the wider of its columns.
    private func scroll(_ host: NSView, _ by: WorkView.Scroll) {
        func all(_ view: NSView) -> [NSScrollView] {
            (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(all)
        }
        guard let scroll = all(host).max(by: { $0.frame.width < $1.frame.width }),
            let document = scroll.documentView
        else { return }
        let clip = scroll.contentView
        var to = clip.bounds
        let way = document.isFlipped ? 1.0 : -1.0
        switch by {
        case .lines(let lines): to.origin.y += way * Double(lines) * Self.line
        case .pages(let pages): to.origin.y += way * pages * clip.bounds.height * (abs(pages) == 1 ? 0.9 : 1)
        case .top: to.origin.y = document.isFlipped ? 0 : document.frame.height
        case .end: to.origin.y = document.isFlipped ? document.frame.height : 0
        }
        clip.scroll(to: clip.constrainBoundsRect(to).origin)
        scroll.reflectScrolledClipView(clip)
    }
}
