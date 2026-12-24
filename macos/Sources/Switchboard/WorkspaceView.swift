import AppKit
import SwiftUI
import SwitchboardKit

/// The workspace's window (boards 242 to 245): the tabs, the header of the
/// one in front, and that tab's panes as the app has them arranged, each
/// drawn from its own screen. It keeps the keys for all of them, so what is
/// typed goes to the server with the tab and the pane it is for, but for what
/// only this window has: the sidebar, a prompt's card and copy mode.
final class WorkspaceView: TypingView, NSMenuItemValidation, NSFontChanging, PaneHost {
    /// What the app does for it.
    struct Outside {
        var send: (ToServer) -> Void = { _ in }
        /// Opens a link from a pane.
        var openLink: (URL, Core.PaneId?) -> Void = { _, _ in }
        /// Types what was dropped on a pane into it.
        var drop: (Dropped, Core.PaneId) -> Void = { _, _ in }
        var openPalette: () -> Void = {}
        /// Opens the menu of what can be done to the tab in front.
        var openMenu: (NSView) -> Void = { _ in }
        /// Opens the menu of a tab in the sidebar, on going to it or not, at a
        /// place on the screen.
        var openTabMenu: (Core.TabId, Bool, NSPoint?) -> Void = { _, _, _ in }
        /// Opens mission control's Notifications on one of them.
        var openNotifications: (Core.ItemId) -> Void = { _ in }
        var say: (String) -> Void = { _ in }
        /// What the window has in front changed.
        var looks: (Actions.InFront) -> Void = { _ in }
        /// The server first knows what the window has in front.
        var told: () -> Void = {}
    }

    var outside = Outside()
    /// The core protocol's connection, whose parts it shows.
    var client: CoreClient? { didSet { if client !== oldValue { (Array(panes.values) + away.values).forEach { $0.grid.forgetReading() } } } }
    var commands: [Command] = [] { didSet { if commands != oldValue { drawAround() } } }

    private(set) var painter: CellPainter
    let pictures: Pictures
    /// Where what is copied goes.
    let pasteboard: NSPasteboard
    private var desk: Desk
    private var kept: Desk.Kept
    private(set) var sidebar: Sidebar
    /// Settings' `sidebar`, as the server last said it.
    private(set) var isSidebarOn = true
    /// What `M-S` last asked of the setting, which goes until the server's
    /// settings, sent a moment later, have it.
    private var sidebarAsked: (isOn: Bool, ask: UUID)?
    private var panes: [Core.PaneId: PaneView] = [:]
    /// Each pane's page, kept as its tab goes behind.
    private var pages: [Core.PaneId: PageView] = [:]
    /// Each pane's, with what is typed in it kept as its tab goes behind.
    private var cards: [Core.PaneId: PromptCard] = [:]
    /// The ones that just went: a Claude drawing its screen again, as it does
    /// at another size, shows none for a moment.
    private var gone: [Core.PaneId: (card: PromptCard, at: Date)] = [:]
    private var dividers: [DividerView] = []
    /// The panes off the window, as they were scrolled and selected in.
    private var away: [Core.PaneId: PaneView] = [:]
    /// The prefix, or `C-w`, when it was the last key pressed, and the pane
    /// it was pressed in: the next is the workspace's too.
    private var lead: (key: Key, pane: Core.PaneId?)?
    /// The second `C-w` last given to a page, which WebKit sends through the
    /// app again when the page has no use for it.
    private var leadGivenToPage: NSEvent?
    /// What was typed of a tab's number that could go on.
    private var tabDigits: (digits: String, until: Date)?
    /// The key being typed is one of the two, which nothing in the window
    /// takes.
    private var isTheServers = false
    /// Words to go to once their pane is on the screen.
    private var sought: (pane: Core.PaneId, words: String)?
    /// The connection the pages' addresses were last said over.
    private weak var pagesTold: CoreClient?
    /// The panes that take easy mode's keys.
    private var easy: Set<Core.PaneId> = []
    /// What the health light names.
    private var stopped: [String] = []

    private lazy var sidebarView = KeyView(typing: typing, takesKeys: false)
    /// Where the sidebar's row lit is.
    private let litRow = Caret()
    private let header = NSHostingView(rootView: AnyView(EmptyView()))
    private let listEdge = DividerView()

    private var looks: (id: UInt64, held: Looks)?
    private var looksView: KeyView?
    private let pdfScroller = PDFScroller()
    /// The boxes with a place among the panes: the coordinator, a picture
    /// over the pane of its note.
    private var seated: [(id: UInt64, seat: Seat, view: CellsView)] = []
    private var boxes: BoxPresenter?
    /// The app's own views of the tabs' PRs and tickets.
    private(set) lazy var work = WorkViews(
        over: self, typing: typing, pictures: pictures,
        openLink: { [weak self] in self?.outside.openLink($0, nil) })
    private var monitor: Any?

    /// How the keys are pressed, once the server has said.
    private var keys: KeyTable?
    /// Whether `M-` is held alone, and the buttons show their keys.
    private(set) var isMetaHeld = false
    private var metaWait: DispatchWorkItem?

    private var sentSize: GridSize?
    private var sentOn: On?
    private var sentFocus: Bool?
    /// What had the keys when last looked, for a page to be given them once.
    private var pageWithKeys: Core.PaneId?

    private static let deskKey = "desk", widthKey = "tabsWidth", foldedKey = "tabsFolded"
    private static let usualWidth = 268.0
    private static let widths = 180.0...480.0
    private let defaults: UserDefaults

    init(
        pictures: Pictures, defaults: UserDefaults = .standard, pasteboard: NSPasteboard = .general
    ) {
        (self.pictures, self.defaults, self.pasteboard) = (pictures, defaults, pasteboard)
        kept = defaults.data(forKey: Self.deskKey)
            .flatMap { try? JSONDecoder().decode(Desk.Kept.self, from: $0) } ?? Desk().kept
        desk = Desk(kept)
        sidebar = Sidebar(folded: Set(defaults.stringArray(forKey: Self.foldedKey) ?? []))
        painter = CellPainter(font: FontChoice.current, scale: 2, theme: .dark)
        super.init(frame: .zero)
        typing = Typing(
            send: { [weak self] in self?.outside.send($0) }, keys: { [weak self] in self?.keys },
            isEasy: { [weak self] in self.map { !$0.isOnWork && $0.on?.pane.map($0.easy.contains) ?? false } ?? false },
            on: { [weak self] in self?.on })
        wantsLayer = true
        clipsToBounds = true
        sidebarView.fills()
        header.sizingOptions = []
        // It goes under the title bar.
        header.safeAreaRegions = []
        addSubview(sidebarView)
        addSubview(header)
        listEdge.moved = { [weak self] in self?.widen(by: $0) }
        listEdge.doubleClicked = { [weak self] in self?.setWidth(Self.usualWidth) }
        addSubview(listEdge)
        boxes = BoxPresenter(
            .main, over: self, pictures: pictures, typing: typing,
            painter: { [unowned self] in painter }, anchor: { nil })
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .flagsChanged, .leftMouseDown, .rightMouseDown]
        ) { [weak self] event in
            guard let self else { return event }
            takeFlags(event)
            if event.type == .flagsChanged { return event }
            leaveSeated(event)
            work.sees(event)
            return pdfTakes(event) || pageTakes(event) ? nil : event
        }
        registerForDraggedTypes(Dropped.types)
        work.closed = { [weak self] in self?.changed() }
        work.pressed = { [weak self] in
            guard let self, let front = desk.front, let its = work.stands(in: front) else { return }
            pressed(its.over)
            work.give(keys: true, in: front)
            changed()
        }
    }

    required init?(coder: NSCoder) { nil }

    deinit { monitor.map(NSEvent.removeMonitor) }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    private var look: Look { Look(theme: painter.theme) }
    private var arrangement: Arrangement? { desk.arrangement }
    private var focused: PaneView? { arrangement?.focused.flatMap { panes[$0] } }

    /// The tab in front and the pane typed in: none while the tabs have the
    /// keys.
    var on: On? { desk.on.map { !sidebar.hasKeys ? $0 : On(tab: $0.tab, pane: nil) } }

    /// The app's own view by the pane in front.
    private var workHere: AppView? {
        work.stands(in: desk.front).flatMap { $0.over == arrangement?.focused ? $0 : nil }
    }
    private var workBeside: AppView? { workHere.flatMap { $0.covers ? nil : $0 } }
    /// Whether what is typed goes to it.
    private var isOnWork: Bool { workHere?.keys == true && !sidebar.hasKeys && withKeys == nil }

    private func give(workKeys: Bool) { desk.front.map { work.give(keys: workKeys, in: $0) } }

    // MARK: What the server sends

    func take(_ message: FromServer) {
        switch message {
        case .hello:
            sentOn = nil
            tell()
            work.serverIsNew()
        case .go(let tab, let pane):
            sidebar.leave()
            sidebar.reveal(tab)
            desk.go(to: tab, pane)
            changed()
        case .show(let tab, let pane, let place):
            desk.show(pane, of: tab, place)
            DispatchQueue.main.asyncAfter(deadline: .now() + Desk.patience + 0.1) { [weak self] in self?.changed() }
            changed()
        case .perform(let name): perform(name)
        case .view(let tab, let view):
            work.show(view, in: tab)
            if view?.keys == true, tab == desk.front { sidebar.leave() }
            changed()
        case .viewLeft(let tab):
            work.give(keys: false, in: tab)
            changed()
        case .viewRun(let tab, let offer): work.run(offer, in: tab)
        case .viewPicture(let tab, let of, let key): work.drew(of, key, in: tab)
        case .look(let isLight, let easy, let stopped):
            (self.easy, self.stopped) = (Set(easy), stopped)
            let theme: Theme = isLight ? .light : .dark
            if theme != painter.theme {
                painter.theme = theme
                panes.values.forEach { $0.grid.refresh() }
            }
            window?.appearance = NSAppearance(named: isLight ? .aqua : .darkAqua)
            arrange()
        case .load(let pane): pages[pane]?.goAgain()
        case .find(let pane, let words):
            sought = (pane, words)
            goToSought()
        case .picture(let key, let width, let height, let pixels):
            pictures.take(key, width: width, height: height, pixels: pixels)
        case .forget(let keys): pictures.forget(keys)
        case .pdf(let key, let bytes): pictures.take(key, pdf: bytes)
        case .boxes(let boxes): show(boxes)
        case .clipboard(let text):
            pasteboard.clearContents()
            pasteboard.setString(text, forType: .string)
        case .keys(let table):
            keys = table
            KeyTable.current = table
            pages.values.forEach { $0.sayKeys() }
            drawAround()
        case .commands, .palette, .output, .exit, .mission, .openView, .closeViews, .notice, .waiting, .preview, .spotlight,
            .tabsChanged, .other:
            break
        }
    }

    /// The tabs, the panes or what they ask changed.
    func changed() {
        if let client, client.isReady { desk.hold(client.inOrder, client.panes) }
        if desk.kept != kept {
            kept = desk.kept
            defaults.set(try? JSONEncoder().encode(kept), forKey: Self.deskKey)
        }
        // A client connecting again has yet to be told of any tab.
        if let client, client.isReady { hold(client.parts) }
        tell()
        // The ones a zoomed pane hides too, so they are there as they are back.
        client?.follow(arrangement?.panes ?? [])
        arrange()
        if let client, client.isReady, client !== pagesTold {
            pagesTold = client
            pages.values.forEach { $0.sayAgain() }
        }
    }

    private func hold(_ parts: Core.Parts) {
        if case .on(let isOn) = parts.settings[Self.setting] {
            if sidebarAsked?.isOn == isOn { sidebarAsked = nil }
            isSidebarOn = sidebarAsked?.isOn ?? isOn
        }
        if !isSidebarOn { sidebar.leave() }
        sidebar.hold(parts, front: desk.front)
        let folded = sidebar.folded.sorted()
        if folded != defaults.stringArray(forKey: Self.foldedKey) ?? [] { defaults.set(folded, forKey: Self.foldedKey) }
    }

    /// Whether the server knows what is in front, and so takes what is chosen
    /// for the app's rather than the terminals'.
    var isTold: Bool { sentOn != nil }

    /// The pictures in every pane there is.
    var placedPictures: Set<Core.PictureId> {
        let grids = (Array(panes.values) + away.values).compactMap(\.grid.text?.grid)
        return Set(grids.flatMap(\.pictures).map(\.picture))
    }

    /// Says what is in front, before anything is typed there.
    private func tell() {
        guard let on, on != sentOn, client?.isReady == true else { return }
        let isFirst = !isTold
        sentOn = on
        outside.send(.here(on))
        if isFirst { outside.told() }
    }

    /// To a tab or a pane of it, out from under a view of the app's own.
    func go(to tab: Core.TabId, _ pane: Core.PaneId?) {
        pane.map(work.reveal)
        take(.go(tab: tab, pane: pane))
    }

    /// Some rows of a pane's screen changed.
    func drew(_ pane: Core.PaneId, _ rows: IndexSet) {
        guard let view = panes[pane], let grid = client?.grid(of: pane) else { return }
        view.grid.take(grid, rows)
        goToSought()
        if !composed.isEmpty { inputContext?.invalidateCharacterCoordinates() }
    }

    private func goToSought() {
        guard let its = sought, let grid = panes[its.pane]?.grid, grid.text != nil else { return }
        sought = nil
        grid.find(its.words)
    }

    /// Forgets all a server sent, before attaching to one again; how the
    /// panes are arranged is the app's.
    func clear() {
        (client, commands, keys, easy, stopped) = (nil, [], nil, [], [])
        (sentSize, sentOn, sentFocus, pageWithKeys) = (nil, nil, nil, nil)
        (panes.values.map { $0 as NSView } + pages.values.map { $0 as NSView } + dividers).forEach { $0.removeFromSuperview() }
        (panes, away, pages, cards, gone, dividers) = ([:], [:], [:], [:], [:], [])
        (sidebar, sidebarAsked) = (Sidebar(folded: sidebar.folded), nil)
        work.clear()
        desk = Desk(kept)
        forgetComposed()
        pictures.clear()
        show(nil)
    }

    // MARK: What only this window does

    /// Changes how the tab in front is arranged.
    private func arrange(_ change: (inout Arrangement) -> Void) {
        desk.arrange(change)
        changed()
    }

    private func perform(_ name: String) {
        let parts = name.split(separator: "-").map(String.init)
        let side = { (word: String) -> Arrangement.Side? in
            switch word {
            case "left": .left
            case "right": .right
            case "up": .up
            case "down": .down
            default: nil
            }
        }
        if name.hasPrefix("select-pane-"), let side = side(parts[2]) { return go(side) }
        if parts.first == "resize", parts.count == 3, let side = side(parts[1]), let cells = Int(parts[2]) {
            return resize(side, cells)
        }
        // What the panes do takes the keys back from the sidebar.
        if ["next-pane", "last-pane", "zoom", "copy-mode", "tool-beside", "tool-alone"].contains(name) { sidebar.leave() }
        switch name {
        case "close-here", "toggle-pin", "copy-reply":
            // A heading is no tab, and without the keys the tab in front's
            // pane isn't listed yet.
            let row = sidebar.hasKeys ? sidebar.on : name == "close-here" ? nil : desk.on
            guard let row else { return Beep.play() }
            outside.send(.listed(name, on: row))
        case "focus-sidebar" where sidebar.hasKeys:
            sidebar.leave()
            changed()
        case "focus-sidebar" where !isSidebarOn, "sidebar-select" where !isSidebarOn: outside.say("The sidebar is off")
        case "next-pane":
            if workBeside?.keys == false { give(workKeys: true) } else {
                desk.arrange { $0.focusNext() }
                if workBeside != nil { give(workKeys: false) }
            }
            changed()
        case "last-pane":
            if let beside = workBeside, arrangement?.panes.count == 1 { give(workKeys: !beside.keys) }
            arrange { $0.focusLast() }
        case "copy-mode" where isOnWork: Beep.play()
        case "zoom": arrange { $0.zoom() }
        case "copy-mode":
            changed()
            focused?.grid.startCopyMode()
        case "focus-sidebar", "sidebar-select":
            sidebar.takeKeys()
            changed()
        case "toggle-sidebar":
            guard let client else { return Beep.play() }
            turnSidebar(on: !isSidebarOn, client)
        case "sidebar-default-width": setWidth(Self.usualWidth)
        case "default-width": !sidebar.hasKeys ? arrange { $0.evenOut() } : setWidth(Self.usualWidth)
        case "tool-beside": arrange { $0.putBeside(true) }
        case "tool-alone": arrange { $0.putBeside(false) }
        // The sidebar has no repository to go by.
        default: Beep.play()
        }
    }

    /// Changes the setting, the app's own sidebar at once.
    private func turnSidebar(on isOn: Bool, _ client: CoreClient) {
        let ask = UUID()
        sidebarAsked = (isOn, ask)
        hold(client.parts)
        changed()
        let settle = { [weak self, weak client] in
            guard let self, let client, sidebarAsked?.ask == ask else { return }
            sidebarAsked = nil
            hold(client.parts)
            changed()
        }
        client.run("set", on: .setting(Self.setting), given: ["value": [String(isOn)]]) { outcome in
            // Its settings follow within a second or so; changed elsewhere
            // since, they never have what was asked.
            if case .refused = outcome { settle() } else { DispatchQueue.main.asyncAfter(deadline: .now() + 3, execute: settle) }
            return false
        }
    }

    /// To the pane on a side, coming round past an edge, the sidebar being the
    /// one left of them all.
    private func go(_ side: Arrangement.Side) {
        if sidebar.hasKeys {
            if side == .right {
                sidebar.leave()
                desk.arrange { [room] in $0.enterFromLeft(in: room) }
                if workBeside != nil { give(workKeys: false) }
            }
        } else if let beside = workBeside, side == (beside.keys ? .left : .right) {
            give(workKeys: !beside.keys)
        } else if let pane = arrangement?.neighbor(side, in: room) {
            desk.arrange { $0.focus(pane) }
            // Its pane is on its left.
            if workBeside != nil { give(workKeys: side == .left) }
        } else if side == .left || side == .right, isSidebarOn, arrangement?.isZoomed != true {
            sidebar.takeKeys()
        } else if side == .left, !isSidebarOn {
            return
        } else if let pane = arrangement?.wrapped(side, in: room) {
            desk.arrange { $0.focus(pane) }
            if workBeside != nil { give(workKeys: side == .left) }
        } else if let beside = workBeside, side == .left || side == .right {
            give(workKeys: !beside.keys)
        }
        changed()
    }

    private func resize(_ side: Arrangement.Side, _ cells: Int) {
        let metrics = painter.metrics
        if sidebar.hasKeys {
            let by = CGFloat(cells) * metrics.width
            if side == .left { widen(by: -by) }
            if side == .right { widen(by: by) }
            return
        }
        let isAcross = side == .left || side == .right
        let points = CGFloat(cells) * (isAcross ? metrics.width : metrics.height)
        arrange { [room] in $0.resize(side, by: points, in: room) }
    }

    private func does(_ what: Sidebar.Does) {
        switch what {
        case .notIts, .moved: break
        case .leave: sidebar.leave()
        case .go(let tab, let pane):
            sidebar.leave()
            sidebar.reveal(tab)
            pane.map(work.reveal)
            desk.go(to: tab, pane)
        case .takeOff(let pane): desk.arrange { $0.takeOff(pane) }
        case .menu(let tab, let toGo): outside.openTabMenu(tab, toGo, besideLitRow)
        case .notifications(let item): outside.openNotifications(item)
        }
        changed()
    }

    private func act(_ act: SidebarView.Act) {
        switch act {
        case .does(let what): return does(what)
        case .menu(let tab):
            // A right click leaves the keys to another window, over which the
            // menu would open.
            window?.makeKeyAndOrderFront(nil)
            return outside.openTabMenu(tab, false, NSEvent.mouseLocation)
        case .run(let command): return run(command)
        case .fold(let group): sidebar.fold(group)
        case .find:
            commitComposed()
            sidebar.find()
        }
        changed()
    }

    /// On the screen, at the sidebar's edge, level with the row lit. SwiftUI
    /// says where it drew that from its window's top left.
    private var besideLitRow: NSPoint? {
        window.map { $0.convertPoint(toScreen: NSPoint(x: listWidth + 6, y: $0.frame.height - litRow.rect.minY)) }
    }

    // MARK: Its places

    private static let setting = "sidebar"

    private var listWidth: CGFloat {
        if !isSidebarOn { return 0 }
        let kept = defaults.double(forKey: Self.widthKey)
        return min(kept == 0 ? Self.usualWidth : kept, max(0, bounds.width - 240))
    }

    private func widen(by points: CGFloat) { setWidth(listWidth + points) }

    private func setWidth(_ width: CGFloat) {
        let held = min(max(width, Self.widths.lowerBound), Self.widths.upperBound)
        defaults.set(held, forKey: Self.widthKey)
        arrange()
    }

    /// Where the panes go.
    private var room: CGRect {
        let gap = Arrangement.gap
        let (left, top) = (listWidth + gap, TabHeader.height + gap)
        let whole = CGRect(
            x: left, y: top, width: max(0, bounds.width - left - gap), height: max(0, bounds.height - top - gap))
        guard let beside = seated.first(where: { $0.seat.pane == nil }) else { return whole }
        let width = whole.width - beside.view.wanted.width - gap
        // Over them where little would be left of them.
        return width < Self.leastBeside ? whole : CGRect(origin: whole.origin, size: CGSize(width: width, height: whole.height))
    }

    private static let leastBeside = 320.0

    /// Puts every view in its place and draws what is around the panes'
    /// screens.
    private func arrange() {
        layer?.backgroundColor = NSColor(look.desk).cgColor
        var (places, gaps) = arrangement?.places(in: room) ?? ([:], [])
        // The pictures shown beside a pane take half of its room.
        var looksPlace: CGRect?
        if let looks, let beside = places[looks.held.pane] != nil ? looks.held.pane : arrangement?.focused,
            let whole = places[beside]
        {
            if looks.held.over {
                looksPlace = whole
            } else {
                let half = ((whole.width - Arrangement.gap) / 2).rounded()
                (places[beside], looksPlace) = (
                    CGRect(x: whole.minX, y: whole.minY, width: half, height: whole.height),
                    CGRect(x: whole.maxX - half, y: whole.minY, width: half, height: whole.height)
                )
            }
        }
        let front = desk.front, workPlace = front.flatMap { work.room(in: $0, &places) }
        place(places)
        while dividers.count > gaps.count { dividers.removeLast().removeFromSuperview() }
        while dividers.count < gaps.count {
            let (view, at) = (DividerView(), dividers.count)
            view.moved = { [weak self] points in
                guard let self, let divider = arrangement?.places(in: room).dividers.dropFirst(at).first else { return }
                arrange { $0.move(divider, by: points) }
            }
            view.doubleClicked = { [weak self] in self?.arrange { $0.evenOut() } }
            dividers.append(view)
            addSubview(view, positioned: .below, relativeTo: sidebarView)
        }
        for (view, gap) in zip(dividers, gaps) { (view.frame, view.isAcross) = (gap.rect, gap.isAcross) }
        goToSought()
        placeLooks(looksPlace)
        // A pane it covers goes on out of sight.
        for (pane, view) in panes { view.isHidden = workPlace != nil && places[pane] == workPlace }
        work.place(workPlace, in: front, hasKeys: isOnWork, look: look)
        work.sayStands()
        placeSeated(places)
        drawAround()
        keepKeys()
        sayLooks()
    }

    private func place(_ places: [Core.PaneId: CGRect]) {
        for (pane, view) in panes where places[pane] == nil {
            view.show(nil)
            view.removeFromSuperview()
            view.grid.isFocused = false
            (panes[pane], away[pane]) = (nil, view)
        }
        let known = client?.isReady == true ? client?.panes : nil
        if let known { away = away.filter { known[$0.key] != nil } }
        for pane in pages.keys where known != nil && known?[pane]?.page == nil {
            panes[pane]?.show(nil)
            pages[pane] = nil
        }
        for (pane, frame) in places {
            let view = panes[pane] ?? away.removeValue(forKey: pane) ?? PaneView(pane: pane, host: self)
            if panes[pane] == nil {
                panes[pane] = view
                addSubview(view, positioned: .below, relativeTo: sidebarView)
                if let grid = client?.grid(of: pane) { view.grid.take(grid, IndexSet()) }
                view.grid.refresh()
            }
            view.frame = frame
            if let address = known?[pane]?.page {
                let page = pages[pane] ?? page(in: pane)
                page.show(address)
                view.show(page)
            }
            if client?.isReady == true { take(prompt: client?.prompt(in: pane), in: pane) }
            view.layoutSubtreeIfNeeded()
        }
        // Not on the screen, one keeps what is typed in it all the same. A
        // client connecting again has yet to be told of any.
        guard client?.isReady == true else { return }
        for pane in Set(cards.keys).union(gone.keys) where places[pane] == nil {
            take(prompt: client?.prompt(in: pane), in: pane)
        }
    }

    private func take(prompt: Core.Prompt?, in pane: Core.PaneId) {
        // One with previews beside its options, or longer than was read, is
        // answered in the pane, which alone has all of it.
        guard let prompt, !prompt.moreInPane else {
            if let card = cards.removeValue(forKey: pane) { gone[pane] = (card, .now) }
            gone = gone.filter { $0.value.at.timeIntervalSinceNow > -2 }
            return
        }
        let wentJustNow = gone.removeValue(forKey: pane).flatMap { $0.at.timeIntervalSinceNow > -2 ? $0.card : nil }
        var card = cards[pane] ?? wentJustNow ?? PromptCard(prompt)
        card.take(prompt)
        cards[pane] = card
        goOn(in: pane)
    }

    private func page(in pane: Core.PaneId) -> PageView {
        let view = PageView(
            pane: pane,
            moved: { [weak self] in self?.client?.went(to: $0, in: pane) },
            typed: { [weak self] in self?.client?.run("go-to-page", on: .pane(pane), given: ["address": [$0]]) },
            openLink: { [weak self] in self?.outside.openLink($0, $1) },
            close: { [weak self] in self?.end(pane) })
        pages[pane] = view
        return view
    }

    private func end(_ pane: Core.PaneId) { client?.run("end-pane", on: .pane(pane)) }

    /// Tells the server which panes are on the screen, and their sizes.
    private func sayLooks() {
        // Until its first grid comes a pane has the room its frame gives it.
        let onScreen = (arrangement?.shown ?? []).compactMap { pane in
            panes[pane].map { view in
                let size = view.grid.size
                return Core.OnScreen(pane: pane, cols: size.cols, rows: size.rows)
            }
        }
        outside.looks(Actions.InFront(tab: on?.tab, pane: isOnWork ? nil : on?.pane, panes: onScreen))
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        layOut()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        layOut()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        layOut()
    }

    /// The grid the whole window holds, by which the server sizes a box it
    /// draws in cells.
    func grid(in window: NSWindow) -> GridSize {
        if painter.metrics.scale != window.backingScaleFactor { setPainter(window.backingScaleFactor) }
        return painter.metrics.grid(in: window.contentLayoutRect.size)
    }

    private func setPainter(_ scale: CGFloat) {
        painter = CellPainter(font: FontChoice.current, scale: scale, theme: painter.theme)
    }

    private func layOut() {
        guard let window else { return }
        let size = grid(in: window)
        if size != sentSize {
            sentSize = size
            outside.send(.resize(size))
        }
        arrange()
        panes.values.forEach { $0.grid.refresh() }
        boxes?.layOut()
    }

    private func refont() {
        setPainter(painter.metrics.scale)
        layOut()
    }

    func changeFont(_ sender: NSFontManager?) {
        guard let sender else { return }
        FontChoice.keep(sender.convert(FontChoice.current))
        refont()
    }

    func validModesForFontPanel(_ fontPanel: NSFontPanel) -> NSFontPanel.ModeMask {
        [.collection, .face, .size]
    }

    @objc func pickFont(_ sender: Any?) {
        NSFontManager.shared.setSelectedFont(FontChoice.current, isMultiple: false)
        NSFontManager.shared.orderFrontFontPanel(sender)
    }

    @objc func makeTextLarger(_ sender: Any?) { setSize(FontChoice.current.pointSize + 1) }
    @objc func makeTextSmaller(_ sender: Any?) { setSize(FontChoice.current.pointSize - 1) }
    @objc func makeTextUsualSize(_ sender: Any?) { setSize(FontChoice.usualSize) }

    private func setSize(_ points: Double) {
        FontChoice.keep(size: points)
        refont()
    }

    // MARK: Around the panes' screens

    private func key(_ command: String) -> String {
        commands.first { $0.name == command }?.pressed(keys) ?? ""
    }

    /// A key shown on its button only while `M-` is held.
    private func heldKey(_ command: String) -> String { isMetaHeld ? key(command) : "" }

    private func name(of pane: Core.PaneId) -> String {
        guard let its = client?.panes[pane] else { return "" }
        return its.runsClaude ? "Claude" : its.page != nil ? "Page" : its.program.isEmpty ? "Terminal" : its.program
    }

    private var unread: Int? {
        if client?.parts.showsNotifications == false { return nil }
        return client?.parts.views["notifications"]?.needsYou ?? 0
    }

    private func drawAround() {
        let width = listWidth
        sidebarView.isHidden = !isSidebarOn
        listEdge.isHidden = !isSidebarOn
        sidebarView.frame = NSRect(x: 0, y: 0, width: width, height: bounds.height)
        listEdge.frame = NSRect(x: width - 3, y: 0, width: 6, height: bounds.height)
        header.frame = NSRect(x: width, y: 0, width: max(0, bounds.width - width), height: TabHeader.height)
        let tabs = client?.inOrder ?? []
        let front = tabs.first { $0.id == desk.front }
        window?.title = front?.name ?? "Switchboard"
        let look = look
        sidebarView.show(
            SidebarView(
                sidebar: sidebar, isWindowKey: hasKeys, front: desk.front,
                panes: Dictionary((front?.panes ?? []).map { ($0, name(of: $0)) }) { _, last in last },
                shown: arrangement?.shown ?? [],
                unread: unread,
                keys: SidebarView.Keys(
                    tabs: Dictionary(tabs.map { ($0.number, tabKey($0.number)) }) { _, last in last }
                        .filter { !$0.value.isEmpty },
                    find: isMetaHeld || sidebar.hasKeys ? "/" : "", notifications: heldKey("notifications"),
                    newTab: heldKey("new-claude-tab"), mission: heldKey("mission-control")),
                stopped: stopped, lit: litRow, act: { [weak self] in self?.act($0) }),
            look: look)
        header.rootView = AnyView(headerView(front).environment(\.look, look))
        let (focused, shown) = (on?.pane, arrangement?.shown ?? [])
        let areKeysBeside = withKeys.map { $0.seat.pane == nil } ?? isOnWork
        for (pane, view) in panes {
            view.show(caption(pane, shown), look: look, isFocused: pane == focused && !areKeysBeside)
            draw(card: pane, in: view)
        }
    }

    private func tabKey(_ number: Int) -> String {
        guard let keys, keys.tabs.indices.contains(number - 1) else { return "" }
        return keys.tabs[number - 1].written
    }

    /// The header's buttons for what a tab can show.
    func segments(of tab: Core.Tab?) -> [TabHeader.Segment] {
        let own = isOnWork ? workHere?.shown.command : nil
        let its = own == nil ? arrangement?.focused.flatMap { client?.panes[$0] } : nil
        let segment = { [self] (title: String, command: String, isLit: Bool) in
            TabHeader.Segment(
                title: title, command: command, isLit: isLit,
                isOffered: commands.first { $0.name == command }?.hidden != true, key: key(command))
        }
        let runs = { (program: String) in its?.runsClaude == false && its?.program == program }
        let hasPage = tab?.panes.contains { client?.panes[$0]?.page != nil } == true
        let artifacts = segment("Artifacts", "browse-artifacts", hasPage)
        return [
            segment("Claude", "focus-claude", its?.runsClaude == true),
            segment("Diff", "diff", runs("diff") || runs("uncommitted diff")),
            segment("PR", "pr-view", runs("PR view") || own == "pr-view"),
            segment("Ticket", "ticket-view", runs("ticket view") || own == "ticket-view"),
            segment("Note", "notes-beside", runs("Notes")),
            segment("History", "history", false),
        ] + (client?.parts.settings["browser_view"] == .on(true) ? [artifacts] : [])
    }

    private func headerView(_ tab: Core.Tab?) -> TabHeader {
        let pr = tab?.pr.flatMap { client?.pr($0) }, ticket = tab?.ticket.flatMap { client?.ticket($0) }
        let links = [
            tab?.pr.map { id in
                TabHeader.Link(
                    words: "PR \(id.split(separator: "#").last ?? "")", url: pr.flatMap { WebLink.url($0.url) })
            },
            tab?.ticket.map { TabHeader.Link(words: $0, url: ticket?.url.flatMap(WebLink.url)) },
        ].compactMap { $0 }
        return TabHeader(
            name: tab?.name ?? "",
            place: [tab?.repository, tab?.branch].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "),
            links: links,
            segments: segments(of: tab),
            listKey: heldKey("toggle-sidebar"),
            paletteKey: isMetaHeld ? keys?.palette.written ?? "" : "",
            leading: isSidebarOn ? 0 : 72,
            stopped: isSidebarOn ? [] : stopped,
            run: { [weak self] in self?.run($0) },
            openLink: { [weak self] in self?.outside.openLink($0, nil) },
            menu: { [weak self] in self?.outside.openMenu($0) },
            toggleList: { [weak self] in self?.perform("toggle-sidebar") },
            openPalette: { [weak self] in self?.outside.openPalette() })
    }

    private func caption(_ pane: Core.PaneId, _ shown: [Core.PaneId]) -> PaneCaption {
        var goKey = ""
        if isMetaHeld, pane != on?.pane {
            let sides: [(Arrangement.Side, String)] = [(.left, "left"), (.right, "right"), (.up, "up"), (.down, "down")]
            let side = sides.first { arrangement?.neighbor($0.0, in: room) == pane }
            goKey = side.map { key("select-pane-\($0.1)") } ?? ""
        }
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let directory = client?.panes[pane]?.directory ?? ""
        return PaneCaption(
            name: name(of: pane),
            detail: directory.hasPrefix(home) ? "~" + directory.dropFirst(home.count) : directory,
            isZoomed: arrangement?.isZoomed == true, isBeside: shown.count > 1, goKey: goKey,
            zoomKey: pane == on?.pane ? heldKey("zoom") : "",
            press: { [weak self] in self?.pressed(pane) },
            zoom: { [weak self] in
                self?.arrange {
                    $0.focus(pane)
                    $0.zoom()
                }
            },
            takeOff: { [weak self] in self?.arrange { $0.takeOff(pane) } },
            menu: { [weak self] view in
                self?.menu(for: pane).popUp(positioning: nil, at: NSPoint(x: 0, y: view.bounds.maxY + 4), in: view)
            })
    }

    private func run(_ command: String) { outside.send(.run(command, on: on)) }

    /// Shows the keys of the buttons once `M-` is held a moment by itself.
    func takeFlags(_ event: NSEvent) {
        let held = event.modifierFlags.intersection([.command, .option, .control, .shift])
        let isHeld = event.type == .flagsChanged && held == keys?.meta.flag && event.windowNumber == window?.windowNumber
        metaWait?.cancel()
        metaWait = nil
        if isHeld {
            let wait = DispatchWorkItem { [weak self] in
                self?.isMetaHeld = true
                self?.drawAround()
            }
            metaWait = wait
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: wait)
        } else if isMetaHeld {
            isMetaHeld = false
            drawAround()
        }
    }

    // MARK: What a Claude asks

    private func draw(card pane: Core.PaneId, in view: PaneView) {
        let hasKeys = pane == on?.pane && withKeys == nil && !isOnWork
        let make = {
            let view = KeyView(typing: self.typing, takesKeys: false)
            view.pages = true
            return view
        }
        view.ask(cards[pane], make: make) { [weak self] holder, card in
            let (width, room) = (view.bounds.width, max(60, view.bounds.height - PaneView.caption))
            holder.show(
                AskCard(
                    card: card, room: CGSize(width: width, height: room), hasKeys: hasKeys,
                    choose: { self?.choose($0, in: pane) },
                    step: { self?.do(card.step($0), in: pane) },
                    cancel: { self?.press(Key(.named("Esc"), Mods()), in: pane) }),
                look: self?.look ?? Look(theme: .dark))
        }
    }

    private func choose(_ at: Int, in pane: Core.PaneId) {
        pressed(pane)
        if let does = cards[pane]?.choose(at) { `do`(does, in: pane) }
    }

    @discardableResult private func press(_ key: Key, in pane: Core.PaneId) -> Bool {
        guard let does = cards[pane]?.press(key), does != .notIts else { return false }
        `do`(does, in: pane)
        return true
    }

    /// Does what the card left for once its words were taken.
    private func goOn(in pane: Core.PaneId) {
        if let does = cards[pane]?.next(), does != .nothing { `do`(does, in: pane) }
    }

    private func `do`(_ does: PromptCard.Does, in pane: Core.PaneId) {
        if case .run(let action, let given) = does, let prompt = cards[pane]?.prompt.id {
            let came = { [weak self] (outcome: Core.Outcome) in
                guard let self else { return false }
                if case .refused = outcome { cards[pane]?.came(false) } else { cards[pane]?.came(true) }
                goOn(in: pane)
                if let view = panes[pane] { draw(card: pane, in: view) }
                return false
            }
            if let client {
                client.run(action, on: .prompt(prompt), given: given, came: came)
            } else {
                _ = came(.refused(why: ""))
                Beep.play()
            }
        }
        if let view = panes[pane] { draw(card: pane, in: view) }
    }

    /// The card typed into, when its row takes words.
    private var cardTypedInto: KeyView? {
        guard let pane = on?.pane, cards[pane]?.isTyping == true, focused?.grid.copyMode == nil, withKeys == nil, !isOnWork else { return nil }
        return panes[pane]?.cardView
    }

    // MARK: The boxes and the pictures beside a pane

    private func show(_ now: Boxes?) {
        looks = now?.shown.lazy.compactMap { box -> (id: UInt64, held: Looks)? in
            guard case .looks(let held) = box.what else { return nil }
            return (box.id, held)
        }.first
        let had = withKeys?.id
        seat(now?.shown ?? [])
        // It took them from the sidebar too.
        if let taking = seated.last(where: \.seat.hasKeys), taking.seat.pane == nil, taking.id != had { sidebar.leave() }
        changed()
        boxes?.show(now)
    }

    /// The box with a place among the panes that has the keys.
    private var withKeys: (id: UInt64, seat: Seat, view: CellsView)? {
        !sidebar.hasKeys ? seated.last { $0.seat.hasKeys } : nil
    }

    private func seat(_ shown: [Box]) {
        let before = seated
        seated = shown.compactMap { box in
            guard box.window == .main, case .cells(let cells) = box.what, let seat = cells.seat else { return nil }
            let view = before.first { $0.id == box.id }?.view
                ?? CellsView(cells, painter: painter, pictures: pictures) { [weak self] in
                    self?.outside.send(.over(box: box.id, $0))
                }
            view.show(cells)
            return (box.id, seat, view)
        }
        for old in before where !seated.contains(where: { $0.id == old.id }) { old.view.removeFromSuperview() }
    }

    private func placeSeated(_ places: [Core.PaneId: CGRect]) {
        let (gap, top) = (Arrangement.gap, TabHeader.height + Arrangement.gap)
        for (_, seat, view) in seated {
            view.painter = painter
            let wanted = view.wanted
            var place = CGRect(
                x: bounds.width - gap - wanted.width, y: top, width: wanted.width,
                height: min(wanted.height, max(0, bounds.height - top - gap)))
            if let pane = seat.pane {
                guard places[pane] != nil, let grid = panes[pane]?.grid else {
                    view.removeFromSuperview()
                    continue
                }
                let whole = convert(grid.bounds, from: grid)
                place = CGRect(
                    x: whole.minX, y: whole.minY, width: min(wanted.width, whole.width),
                    height: min(wanted.height, whole.height))
            }
            // Over the panes, under the boxes.
            if view.superview == nil { addSubview(view, positioned: .below, relativeTo: sidebarView) }
            view.frame = place
        }
    }

    /// A press anywhere else gives the keys back from what is beside the
    /// panes.
    private func leaveSeated(_ event: NSEvent) {
        guard [.leftMouseDown, .rightMouseDown].contains(event.type), let window, event.window === window,
            boxes?.isBlocking != true, let its = withKeys, its.seat.pane == nil,
            !its.view.frame.contains(convert(event.locationInWindow, from: nil))
        else { return }
        outside.send(.act(box: its.id, .close))
    }

    private func placeLooks(_ place: CGRect?) {
        guard let looks, let place else {
            looksView?.removeFromSuperview()
            looksView = nil
            return
        }
        let view = looksView ?? KeyView(typing: typing, takesKeys: false)
        if looksView == nil {
            view.fills()
            view.wantsLayer = true
            view.layer?.cornerRadius = 10
            view.layer?.masksToBounds = true
            // Over the panes, under the boxes.
            addSubview(view, positioned: .below, relativeTo: sidebarView)
            looksView = view
        }
        view.frame = place
        view.show(
            LooksView(
                looks: looks.held, pictures: pictures, scroller: pdfScroller,
                openLink: { [weak self] in self?.outside.openLink($0, nil) },
                act: { [weak self] in self?.outside.send(.act(box: looks.id, $0)) }),
            look: look)
    }

    /// PDFKit takes the mouse over its pages, and the keys after a click: a
    /// press there chooses the PDF as one on a picture does, a right one
    /// opens its menu, and the keys stay the server's.
    private func pdfTakes(_ event: NSEvent) -> Bool {
        guard let window, event.window === window, let looks, let looksView else { return false }
        if event.type == .keyDown {
            let held = window.firstResponder as? NSView
            if held?.isDescendant(of: looksView) == true, typing.press(of: event) != .mac {
                window.makeFirstResponder(self)
            }
            return false
        }
        guard let hit = window.contentView?.hitTest(event.locationInWindow),
            let at = pdfScroller.place(of: hit)
        else { return false }
        let isMenu = event.type == .rightMouseDown || event.modifierFlags.contains(.control)
        if isMenu || at != looks.held.chosen { outside.send(.act(box: looks.id, isMenu ? .take(at) : .go(at))) }
        return isMenu
    }

    // MARK: The pages

    /// Gives a page the keys as its pane gets them, and takes them back as
    /// another does.
    private func keepKeys() {
        let page = withKeys == nil && !isOnWork ? on?.pane.flatMap { pane in panes[pane]?.page.map { (pane, $0) } } : nil
        // A page closed with the keys leaves them to no view.
        if page == nil, window?.firstResponder === window { window?.makeFirstResponder(self) }
        let isHeldByAnother = pages.contains { $0.key != page?.0 && $0.value.hasKeys }
        if page?.0 == pageWithKeys, !isHeldByAnother { return }
        pageWithKeys = page?.0
        if let page {
            if !page.1.hasKeys { page.1.takeKeys() }
        } else if isHeldByAnother || window?.firstResponder !== self {
            window?.makeFirstResponder(self)
        }
    }

    /// What a page is typed or clicked that isn't the page's: the workspace's
    /// `M-` keys, one that leads with the key after it, and the view's own. A
    /// click gives its pane the keys on its way.
    func pageTakes(_ event: NSEvent) -> Bool {
        guard let window, event.window === window else { return false }
        guard event.type == .keyDown else {
            let hit = window.contentView?.hitTest(event.locationInWindow)
            let page = panes.first { hit != nil && $0.value.page.map(hit!.isDescendant) == true }
            if page != nil { lead = nil }
            if let page, on?.pane != page.key || isOnWork {
                pageWithKeys = page.key
                pressed(page.key)
            }
            return false
        }
        guard event !== leadGivenToPage, let view = pages.values.first(where: \.hasKeys) else { return false }
        let press = typing.press(of: event)
        if let lead, lead.pane == view.pane {
            let isTaken = pageTakes(press, typing: event.characters ?? "", after: lead.key)
            if !isTaken { leadGivenToPage = event }
            return isTaken
        }
        lead = nil
        guard case .key(let key) = press else { return false }
        if view.press(key) { return true }
        guard keys?.takesFromPage(key) == true || keys?.leads(key) == true else { return false }
        sendKey(press)
        return true
    }

    /// The key after one that leads. `C-w` twice is the page's once, and the
    /// server's too, which waits for a key after the first.
    private func pageTakes(_ press: KeyMap.Press, typing text: String, after lead: Key) -> Bool {
        switch press {
        case .mac: return false
        case .text: KeyMap.keys(typing: text).forEach { sendKey(.key($0)) }
        case .key, .program: sendKey(press)
        }
        let isForPage = press == .key(lead) && !lead.mods.alt
        return !isForPage
    }

    // MARK: The panes' screens

    var hasKeys: Bool { window?.isKeyWindow == true || boxes?.owns(NSApp.keyWindow) == true }

    func pressed(_ pane: Core.PaneId) {
        commitComposed()
        sidebar.leave()
        desk.arrange { $0.focus(pane) }
        if workBeside != nil { give(workKeys: false) }
        changed()
    }

    func openLink(_ url: URL, from pane: Core.PaneId) { outside.openLink(url, pane) }

    func menu(for pane: Core.PaneId) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ title: String, isOn: Bool = true, _ act: @escaping () -> Void) {
            let item = ActionItem(title, act)
            item.isEnabled = isOn
            menu.addItem(item)
        }
        let on = desk.on.map { On(tab: $0.tab, pane: pane) }
        let isBeside = (arrangement?.panes.count ?? 0) > 1
        add("Copy", isOn: panes[pane]?.grid.hasSelection == true) { [weak self] in self?.panes[pane]?.grid.copySelection() }
        add("Paste") { [weak self] in
            self?.pressed(pane)
            self?.paste(nil)
        }
        menu.addItem(.separator())
        for (title, command) in [("Split to the Right", "split-right"), ("Split Below", "split-down")] {
            add(title) { [weak self] in self?.outside.send(.run(command, on: on)) }
        }
        add(arrangement?.isZoomed == true ? "Show the Other Panes" : "Fill the Window", isOn: isBeside) {
            [weak self] in
            self?.arrange {
                $0.focus(pane)
                $0.zoom()
            }
        }
        add("Take Off the Screen", isOn: isBeside) { [weak self] in self?.arrange { $0.takeOff(pane) } }
        menu.addItem(.separator())
        add("End Pane") { [weak self] in self?.end(pane) }
        return menu
    }

    /// A window of the app's took or lost the keys, which the server is told
    /// of the app as a whole.
    func focusChanged() {
        if !hasKeys { commitComposed() }
        let isInFront = NSApp.isActive && NSApp.keyWindow != nil
        if isInFront != sentFocus {
            sentFocus = isInFront
            outside.send(.focus(isInFront))
            work.isAppInFront = isInFront
        }
        panes.values.forEach { $0.grid.keysChanged() }
        if sidebar.hasKeys { drawAround() }
    }

    // MARK: What is being composed

    func composed(in pane: Core.PaneId) -> String {
        let isTypedThere =
            on?.pane == pane && boxes?.composedRect == nil && cardTypedInto == nil && withKeys == nil && !isOnWork
        return isTypedThere ? composed : ""
    }

    override var composedRect: NSRect {
        if let inBox = boxes?.composedRect { return inBox }
        if let its = withKeys?.view { return convert(its.lentRect, from: its) }
        if sidebar.filter != nil { return convert(sidebarView.lentRect, from: sidebarView) }
        if let card = cardTypedInto { return convert(card.lentRect, from: card) }
        if let inWork = work.composedRect { return inWork }
        guard let grid = focused?.grid else { return .zero }
        return convert(grid.composedRect, from: grid)
    }

    override func redrawComposed() {
        boxes?.compose(composed)
        let typedInto = boxes?.composedRect == nil ? withKeys?.id : nil
        for its in seated { its.view.lent = its.id == typedInto ? composed : "" }
        sidebarView.lent = sidebar.filter != nil && boxes?.composedRect == nil ? composed : ""
        for view in panes.values { view.cardView?.lent = view.cardView === cardTypedInto ? composed : "" }
        work.compose(boxes?.composedRect == nil ? composed : "")
        focused?.grid.needsDisplay = true
    }

    // MARK: The keyboard

    /// A key a page has no use for comes here from the views in it, where one
    /// bound still does what it is bound to, but not the page's own `C-w`.
    override func keyDown(with event: NSEvent) {
        if event === leadGivenToPage { return }
        super.keyDown(with: event)
    }

    /// What goes to the pane's program brings it back to its live rows; a
    /// key of the workspace's leaves it where it is scrolled to.
    override func willType(_ key: Key?) {
        let wasLed = lead != nil
        lead = wasLed ? nil : key.flatMap { keys?.leads($0) == true ? ($0, on?.pane) : nil }
        isTheServers = isTabs(key, after: wasLed) || wasLed || lead != nil
        if isTheServers || key.map({ keys?.isBound($0) == true }) == true { return }
        guard !sidebar.hasKeys, boxes?.isBlocking != true, withKeys == nil, !isOnWork, let grid = focused?.grid, grid.copyMode == nil
        else { return }
        grid.settle()
    }

    /// Whether a key is a digit of a tab's number after its first, which the
    /// server waits for while an open tab's could still grow
    /// (src/mux/tab_digits.rs).
    private func isTabs(_ key: Key?, after wasLed: Bool) -> Bool {
        let before = tabDigits.flatMap { $0.until > .now ? $0.digits : nil }
        tabDigits = nil
        guard let key else { return false }
        var digits = keys?.tab(key).map(String.init)
        if case .char(let scalar) = key.code, key.mods == Mods(), "0"..."9" ~= scalar, before != nil || wasLed {
            digits = (before ?? "") + String(scalar)
        }
        guard let digits else { return false }
        let grows = client?.inOrder.contains { String($0.number).hasPrefix(digits) && String($0.number) != digits }
        // Longer than the longest the server waits.
        if grows == true { tabDigits = (digits, .now + 1.2) }
        return before != nil && key.mods == Mods()
    }

    override func takes(_ key: Key) -> Bool {
        if boxes?.isBlocking == true || withKeys != nil || isTheServers { return false }
        if scrollsPDF(key) { return true }
        // A chosen picture has the keys, and the `M-` ones are the server's.
        if looks?.held.chosen != nil || key.mods.alt { return false }
        if sidebar.hasKeys {
            let what = sidebar.press(key)
            if what == .notIts { return false }
            does(what)
            return true
        }
        if isOnWork {
            if keys?.isWorkspaces(key) != false { return false }
            work.press(key)
            return true
        }
        guard let view = focused else { return false }
        return view.grid.copyModeTakes(key) || view.cardView?.takes(key) == true || press(key, in: view.pane)
    }

    override func takes(pasted text: String) -> Bool {
        if boxes?.isBlocking == true || withKeys != nil || looks?.held.chosen != nil { return false }
        if sidebar.hasKeys {
            sidebar.paste(text.split(whereSeparator: \.isNewline).joined(separator: " "))
            changed()
            return true
        }
        if isOnWork {
            work.paste(text)
            return true
        }
        let line = text.split(whereSeparator: \.isNewline).joined(separator: " ")
        if focused?.grid.copyModeTakes(pasted: line) == true { return true }
        guard let pane = on?.pane, cardTypedInto != nil else { return false }
        cards[pane]?.type(line)
        `do`(.nothing, in: pane)
        return true
    }

    /// The chosen PDF's pages, which only the app has, move by its keys.
    private func scrollsPDF(_ key: Key) -> Bool {
        guard let held = looks?.held, let chosen = held.chosen, held.items.indices.contains(chosen),
            held.items[chosen].pdf
        else { return false }
        return pdfScroller.press(key, at: chosen, isAlone: held.items.count == 1)
    }

    /// Only easy mode has something to cut, and takes the key itself.
    @objc func cut(_ sender: Any?) {
        sendKey(.key(Key(.char("x"), Mods(shift: true, alt: true, ctrl: true))))
    }

    @objc func copy(_ sender: Any?) { if !isOnWork { focused?.grid.copySelection() } }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(paste): NSPasteboard.general.string(forType: .string) != nil
        case #selector(cut): typing.isEasy()
        case #selector(copy(_:)): !isOnWork && focused?.grid.hasSelection == true
        default: true
        }
    }

    // MARK: Drops

    /// The pane a drop would be typed into: none under a box, which would
    /// hide it.
    private func target(of drag: NSDraggingInfo) -> Core.PaneId? {
        guard boxes?.isBlocking != true else { return nil }
        let at = convert(drag.draggingLocation, from: nil)
        if seated.contains(where: { $0.view.superview != nil && $0.view.frame.contains(at) }) { return nil }
        return panes.first { !$0.value.isHidden && $0.value.frame.contains(at) }?.key
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        draggingUpdated(sender)
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        let isTaken = target(of: sender) != nil && Dropped.isIn(sender.draggingPasteboard)
        return isTaken ? .copy : []
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard let pane = target(of: sender), let dropped = Dropped(sender.draggingPasteboard)
        else { return false }
        outside.drop(dropped, pane)
        return true
    }
}

/// An item of a menu that does what it is given.
final class ActionItem: NSMenuItem {
    private let act: () -> Void

    init(_ title: String, _ act: @escaping () -> Void) {
        self.act = act
        super.init(title: title, action: #selector(choose), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) { fatalError("made in code alone") }

    @objc private func choose() { act() }
}
