import AppKit
import SwitchboardKit

/// The workspace as the server composed it, drawn natively: its cells in
/// your font, its pictures as images at the display's scale, a pane's
/// history at any pixel; and what you type and point at, sent as it is.
/// What is shown and what a key does is the server's to say.
final class WorkspaceView: TypingView, NSMenuItemValidation, NSFontChanging {
    var send: (ToServer) -> Void = { _ in }
    /// Opens a link from a pane.
    var openLink: (URL, Int?) -> Void = { _, _ in }
    /// Types what was dropped on a pane into it.
    var drop: (Dropped, Int) -> Void = { _, _ in }

    private(set) var painter: CellPainter
    private var cells = Cells()
    private var screen: Screen?
    let pictures: Pictures
    /// Each tab's page, and the view of it, kept as the tab goes behind.
    private var pages: [Int: Page] = [:]
    private var pageViews: [Int: PageView] = [:]
    /// The pane of the page that had the keys when last looked.
    private var pageWithKeys: Int?
    /// The panes at a place between two rows, over the screen's cells.
    private var scrolled: [Int: ScrolledPaneView] = [:]
    /// The panes the server has scrolled back.
    private var scrolledBack: Set<Int> = []
    private var looks: (id: UInt64, held: Looks)?
    private var looksView: KeyView?
    private let pdfScroller = PDFScroller()
    private var boxes: BoxPresenter?
    /// The app's own views of the tabs' PRs and tickets.
    private(set) lazy var work = WorkViews(
        over: self, typing: typing, pictures: pictures,
        openLink: { [weak self] in self?.openLink($0, nil) })
    /// The next key is the workspace's, after one that waits for another.
    private var isKeyAwaited = false
    private var monitor: Any?

    /// How the keys are pressed, once the server has said.
    private var keys: KeyTable?
    /// Where the cursor is, or last was.
    private(set) var lastCursor = (x: 0, y: 0)

    private var sentSize: GridSize?
    private var pointer = NSCursor.iBeam
    private var isCursorOn = true
    private var blinking: Timer?

    /// The pane the trackpad's gesture began over, kept to its end.
    private var gesturePane: Int?
    /// What was scrolled and is short of a notch, in points.
    private var wheel = CGSize.zero
    private var lastMove: Mouse?
    /// The buttons whose press was sent, so what follows one that wasn't (on
    /// the title bar, or opening a link) isn't either.
    private var held: Set<Mouse.Button> = []

    init(pictures: Pictures) {
        self.pictures = pictures
        painter = CellPainter(font: FontChoice.current, scale: 2, theme: .dark)
        super.init(frame: .zero)
        typing = Typing(
            send: { [weak self] in self?.send($0) }, keys: { [weak self] in self?.keys },
            isEasy: { [weak self] in self?.screen?.easy == true })
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        clipsToBounds = true
        boxes = BoxPresenter(
            .main, over: self, pictures: pictures, typing: typing,
            painter: { [unowned self] in painter },
            place: { [unowned self] in rect($0[0], $0[1], 1, 1) }, anchor: { nil })
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .leftMouseDown, .rightMouseDown]
        ) { [weak self] in
            self?.work.sees($0)
            return self?.pdfTakes($0) == true || self?.pageTakes($0) == true ? nil : $0
        }
        registerForDraggedTypes(Dropped.types)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    required init?(coder: NSCoder) { nil }

    deinit { monitor.map(NSEvent.removeMonitor) }

    /// The painter of its cells, which mission control's boxes share.
    var cellPainter: CellPainter { painter }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    // MARK: What the server sends

    func take(_ message: FromServer) {
        switch message {
        case .screen(let screen): show(screen)
        case .history(let history): show(history)
        case .picture(let key, let width, let height, let pixels):
            pictures.take(key, width: width, height: height, pixels: pixels)
            for placed in screen?.pictures ?? [] where placed.key == key {
                setNeedsDisplay(rect(placed.x, placed.y, placed.cols, placed.rows))
            }
        case .forget(let keys):
            pictures.forget(keys)
        case .pdf(let key, let bytes): pictures.take(key, pdf: bytes)
        case .boxes(let boxes): show(boxes)
        case .page(let tab, let page):
            pages[tab] = page
            if let page { pageViews[tab]?.goAgain(to: page) }
            if page == nil { pageViews.removeValue(forKey: tab)?.removeFromSuperview() }
            placePage()
        case .pointer(let name):
            pointer = cursor(named: name)
            if let window, window.isKeyWindow, isUnderMouse(window) { pointer.set() }
        case .clipboard(let text):
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        case .keys(let table):
            keys = table
            KeyTable.current = table
            pageViews.values.forEach { $0.sayKeys() }
        case .view(let tab, let shown):
            work.show(shown, in: tab)
            placeWork()
        case .viewRun(let tab, let offer): work.run(offer, in: tab)
        case .viewPicture(let tab, let of, let key): work.drew(of, key, in: tab)
        case .hello: work.serverIsNew()
        case .commands, .palette, .output, .exit, .mission, .openView, .closeViews, .notice, .waiting, .preview, .spotlight,
            .tabsChanged, .other:
            break
        }
    }

    /// Forgets all a server sent, before attaching to one again.
    func clear() {
        (cells, screen, pages) = (Cells(), nil, [:])
        (scrolledBack, lastMove, sentSize) = ([], nil, nil)
        keys = nil
        forgetComposed()
        (sentFocus, pageWithKeys) = (nil, nil)
        pictures.clear()
        for view in pageViews.values { view.removeFromSuperview() }
        pageViews = [:]
        work.clear()
        isKeyAwaited = false
        show(nil)
        for pane in scrolled.keys { endScroll(pane) }
        placePage()
    }

    private func show(_ now: Screen) {
        let before = screen
        screen = now
        let rows = cells.take(now)
        let theme: Theme = now.light == true ? .light : .dark
        let isAnotherFrame =
            theme != painter.theme || before?.cols != now.cols || before?.rows != now.rows
            || before?.panes.map(\.x) != now.panes.map(\.x)
        if theme != painter.theme {
            painter.theme = theme
            placeLooks()
            window?.appearance = NSAppearance(named: theme.isLight ? .aqua : .darkAqua)
        }
        if let cursor = now.cursor {
            if !composed.isEmpty, lastCursor != (cursor.x, cursor.y) { needsDisplay = true }
            lastCursor = (cursor.x, cursor.y)
        }
        let title = now.title ?? ""
        window?.title = title.isEmpty ? "Switchboard" : title
        if isAnotherFrame { needsDisplay = true }
        for row in rows { setNeedsDisplay(rect(0, row, now.cols, 1)) }
        if rows.contains(0) { setNeedsDisplay(NSRect(x: 0, y: 0, width: bounds.width, height: bar)) }
        if before?.cursor != now.cursor {
            isCursorOn = true
            redrawCursor(before?.cursor)
            redrawCursor(now.cursor)
            startBlinking()
        }
        if before?.pictures != now.pictures {
            for placed in (before?.pictures ?? []) + now.pictures {
                setNeedsDisplay(rect(placed.x, placed.y, placed.cols, placed.rows))
            }
        }
        for (pane, view) in scrolled {
            guard now.panes.contains(view.area) else {
                endScroll(pane)
                continue
            }
            view.tint = cells.tint(of: view.area)
        }
        placePage()
        placeWork()
    }

    private func show(_ history: History) {
        if history.top < history.live {
            scrolledBack.insert(history.pane)
        } else {
            scrolledBack.remove(history.pane)
        }
        guard let view = scrolled[history.pane] else { return }
        view.take(history)
        if view.scroll.isLive { endScroll(history.pane) }
    }

    private func endScroll(_ pane: Int) {
        scrolled.removeValue(forKey: pane)?.removeFromSuperview()
    }

    // MARK: The boxes and the side panel

    private func show(_ now: Boxes?) {
        let found = now?.shown.lazy.compactMap { box -> (id: UInt64, held: Looks)? in
            guard case .looks(let held) = box.what else { return nil }
            return (box.id, held)
        }.first
        looks = found
        placeLooks()
        boxes?.show(now)
    }

    private func placeLooks() {
        guard let looks else {
            looksView?.removeFromSuperview()
            looksView = nil
            return
        }
        let view = looksView ?? KeyView(typing: typing, takesKeys: false)
        if looksView == nil {
            view.fills()
            // Under the boxes.
            addSubview(view, positioned: .below, relativeTo: nil)
            looksView = view
        }
        let shown = LooksView(
            looks: looks.held, pictures: pictures, scroller: pdfScroller,
            openLink: { [weak self] in self?.openLink($0, nil) },
            act: { [weak self] in self?.send(.act(box: looks.id, $0)) })
        let frame = rect(looks.held.x, looks.held.y, looks.held.cols, looks.held.rows)
        view.holes = looks.held.under.filter { $0.count == 4 }.map {
            rect($0[0], $0[1], $0[2], $0[3]).offsetBy(dx: -frame.minX, dy: -frame.minY)
        }
        view.show(shown.mask(Holed(holes: view.holes)), look: Look(theme: painter.theme))
        view.frame = frame
    }

    /// Where the app's own view of a PR or a ticket is drawn.
    private var workArea: NSRect? {
        screen?.view.flatMap { $0.covered ? nil : rect($0.x, $0.y, $0.cols, $0.rows) }
    }

    /// Whether the mouse is on it, whose empty parts pass on what they are
    /// given, which is never the pane's under it.
    private func isOnWork(_ event: NSEvent) -> Bool {
        workArea?.contains(convert(event.locationInWindow, from: nil)) == true
    }

    private func placeWork() {
        let area = screen?.view
        if let workArea {
            // One scrolled back is drawn over everything.
            for (pane, view) in scrolled where view.frame.intersects(workArea) { endScroll(pane) }
        }
        work.place(
            workArea, in: screen?.tab,
            hasKeys: area?.focused == true, look: Look(theme: painter.theme))
    }

    private func placePage() {
        let page = screen?.tab.flatMap { tab in pages[tab].map { (tab, $0) } }
        let area = page.flatMap { page in
            screen?.panes.first { $0.pane == page.1.pane && !$0.covered && $0.rows > 1 }
        }
        for (tab, view) in pageViews where tab != page?.0 || area == nil { view.isHidden = true }
        guard let (tab, shown) = page, let area else { return keepKeys(nil, nil) }
        let place = rect(area.x, area.y, area.cols, area.rows)
        if let view = screen?.view, place.intersects(rect(view.x, view.y, view.cols, view.rows)) {
            // The tab's PR or ticket is in its place.
            pageViews[tab]?.isHidden = true
            return keepKeys(nil, pageViews[tab])
        }
        let view = pageViews[tab] ?? open(shown, in: tab)
        view.frame = place
        view.show(shown, background: painter.theme.background)
        view.isHidden = false
        keepKeys(area.focused == true ? shown.pane : nil, view)
    }

    private func open(_ page: Page, in tab: Int) -> PageView {
        let view = PageView(
            pane: page.pane,
            moved: { [weak self] address in
                guard let self else { return }
                pages[tab] = pages[tab].map { Page(pane: $0.pane, address: address) }
                send(.page(tab: tab, address: address))
            },
            typed: { [weak self] in self?.send(.go(tab: tab, typed: $0)) },
            openLink: { [weak self] in self?.openLink($0, $1) },
            close: { [weak self] in self?.send(.shut(tab: tab)) })
        pageViews[tab] = view
        addSubview(view, positioned: .below, relativeTo: nil)
        return view
    }

    /// Gives the page the keys as the server gives them its pane, and takes
    /// them back as it takes them away.
    private func keepKeys(_ pane: Int?, _ view: PageView?) {
        // A page closed with the keys leaves them to no view.
        if pane == nil, window?.firstResponder === window { window?.makeFirstResponder(self) }
        let isHeldByHidden = pageViews.values.contains { $0.isHidden && $0.hasKeys }
        if pane == pageWithKeys, !isHeldByHidden { return }
        pageWithKeys = pane
        if pane != nil, let view {
            if !view.hasKeys { view.takeKeys() }
        } else if isHeldByHidden || view?.hasKeys == true {
            window?.makeFirstResponder(self)
        }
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
        if isMenu || at != looks.held.chosen { send(.act(box: looks.id, isMenu ? .take(at) : .go(at))) }
        return isMenu
    }

    /// What a page is typed or clicked that isn't the page's: the workspace's
    /// `M-` keys, and the view's own. A click gives its pane
    /// the focus on its way.
    private func pageTakes(_ event: NSEvent) -> Bool {
        guard let window, event.window === window, let tab = screen?.tab,
            let view = pageViews[tab], !view.isHidden
        else { return false }
        guard event.type == .keyDown else {
            let hit = window.contentView?.hitTest(event.locationInWindow)
            if hit?.isDescendant(of: view) == true, pageWithKeys != view.pane {
                send(.pane(view.pane))
            }
            return false
        }
        guard view.hasKeys, case .key(let key) = typing.press(of: event) else { return false }
        if view.press(key) { return true }
        guard keys?.takesFromPage(key) == true else { return false }
        typing.send(.key(key))
        return true
    }

    // MARK: Its size

    /// The title bar's height, the workspace starting under it.
    private var bar: CGFloat {
        guard let window else { return 0 }
        return max(0, bounds.height - window.contentLayoutRect.height)
    }

    /// The grid a window this size holds.
    func grid(in window: NSWindow) -> GridSize {
        if painter.metrics.scale != window.backingScaleFactor { setPainter(window.backingScaleFactor) }
        return painter.metrics.grid(in: window.contentLayoutRect.size)
    }

    private func setPainter(_ scale: CGFloat) {
        painter = CellPainter(font: FontChoice.current, scale: scale, theme: painter.theme)
    }

    private func resize() {
        guard let window else { return }
        let size = grid(in: window)
        if size != sentSize {
            sentSize = size
            for pane in scrolled.keys { endScroll(pane) }
            send(.resize(size))
        }
        placePage()
        placeWork()
        placeLooks()
        boxes?.layOut()
        needsDisplay = true
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        resize()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        resize()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        resize()
    }

    private func refont() {
        setPainter(painter.metrics.scale)
        for pane in scrolled.keys { endScroll(pane) }
        resize()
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

    // MARK: Drawing

    /// The rectangle some cells fill.
    func rect(_ x: Int, _ y: Int, _ cols: Int, _ rows: Int) -> NSRect {
        let metrics = painter.metrics
        return NSRect(
            x: CGFloat(x) * metrics.width, y: bar + CGFloat(y) * metrics.height,
            width: CGFloat(cols) * metrics.width, height: CGFloat(rows) * metrics.height)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        drawAround(context)
        for (y, row) in cells.rows.enumerated() where needsToDraw(rect(0, y, cells.cols, 1)) {
            painter.draw(withCursor(row, y), at: rect(0, y, 1, 1).origin, in: context)
        }
        for placed in screen?.pictures ?? []
        where needsToDraw(rect(placed.x, placed.y, placed.cols, placed.rows)) {
            pictures.draw(placed, in: context, rect: rect)
        }
        drawThinCursor(context)
        drawComposed()
    }

    /// The title bar and what the grid leaves of the window, the color of
    /// what they are beside: the sidebar's as wide as it is, then the app's.
    private func drawAround(_ context: CGContext) {
        let background = painter.theme.background
        context.setFillColor(background.cgColor)
        context.fill(bounds)
        guard let first = screen?.panes.map(\.x).min(), first > 1, let corner = cells[0, 0] else {
            return
        }
        // The line at the sidebar's edge is no part of it.
        let sidebar = rect(0, 0, first - 1, 1).width
        context.setFillColor(painter.theme.rgb(corner.bg, standard: background).cgColor)
        context.fill(CGRect(x: 0, y: 0, width: sidebar, height: bounds.height))
    }

    private var cursor: Cursor? { screen?.cursor }
    private var hasKeys: Bool {
        window?.isKeyWindow == true || boxes?.owns(NSApp.keyWindow) == true
    }

    private func isBlock(_ cursor: Cursor) -> Bool {
        cursor.shape == .block || cursor.shape == .standard
    }

    /// A row with a block cursor in it, the character under it in the
    /// cell's background.
    private func withCursor(_ row: [Cell], _ y: Int) -> [Cell] {
        guard let cursor, cursor.y == y, isBlock(cursor), hasKeys, isCursorOn,
            row.indices.contains(cursor.x)
        else { return row }
        var row = row
        row[cursor.x].attributes.subtract([.reversed, .dim])
        row[cursor.x].fg = .rgb(
            painter.theme.background.red, painter.theme.background.green,
            painter.theme.background.blue)
        row[cursor.x].bg = .rgb(
            painter.theme.text.red, painter.theme.text.green, painter.theme.text.blue)
        return row
    }

    private func drawThinCursor(_ context: CGContext) {
        guard let cursor, isCursorOn || !hasKeys else { return }
        let cell = rect(cursor.x, cursor.y, 1, 1)
        guard needsToDraw(cell) else { return }
        context.setFillColor(painter.theme.text.cgColor)
        let thin = max(1, painter.metrics.snapped(cell.width / 8))
        if !hasKeys {
            // An outline while another window has the keys.
            context.setStrokeColor(painter.theme.text.cgColor)
            context.stroke(cell.insetBy(dx: 0.5, dy: 0.5), width: 1)
        } else if cursor.shape == .bar {
            context.fill(CGRect(x: cell.minX, y: cell.minY, width: thin, height: cell.height))
        } else if cursor.shape == .underline {
            context.fill(CGRect(x: cell.minX, y: cell.maxY - thin, width: cell.width, height: thin))
        }
    }

    private func redrawCursor(_ cursor: Cursor?) {
        guard let cursor else { return }
        // Its row, since a ligature it was in joins again.
        setNeedsDisplay(rect(0, cursor.y, cells.cols, 1))
    }

    private func startBlinking() {
        blinking?.invalidate()
        blinking = nil
        guard cursor?.blinks == true, hasKeys else { return }
        blinking = .scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            guard let self else { return }
            isCursorOn.toggle()
            redrawCursor(cursor)
        }
    }

    private var sentFocus: Bool?

    /// A window of the app's took or lost the keys, which the server is told
    /// of the app as a whole.
    func focusChanged() {
        if !hasKeys { commitComposed() }
        let isInFront = NSApp.isActive && NSApp.keyWindow != nil
        if isInFront != sentFocus {
            sentFocus = isInFront
            send(.focus(isInFront))
            work.isAppInFront = isInFront
        }
        isCursorOn = true
        redrawCursor(cursor)
        startBlinking()
    }

    // MARK: What is being composed

    /// At the cursor, or where it last was while the program hides it,
    /// moved left to fit the window.
    override var composedRect: NSRect {
        if let inBox = boxes?.composedRect ?? work.composedRect { return inBox }
        // A box drawn in cells over the panes has a cursor of its own.
        let isUnderBox = screen?.cursor == nil && screen?.panes.contains { $0.covered } == true
        let cursor = (isUnderBox ? cells.fieldCursor : nil) ?? lastCursor
        let at = rect(cursor.x, cursor.y, 1, 1)
        let width = painter.composed(composed).size().width.rounded(.up)
        let x = max(0, min(at.minX, bounds.width - width))
        return NSRect(x: x, y: at.minY, width: max(width, at.width), height: at.height)
    }

    override func redrawComposed() {
        boxes?.compose(composed)
        work.compose(composed)
        if !composed.isEmpty { setNeedsDisplay(composedRect) }
    }

    private func drawComposed() {
        if composed.isEmpty || boxes?.composedRect != nil || work.composedRect != nil { return }
        let rect = composedRect
        painter.theme.background.nsColor.setFill()
        rect.fill()
        painter.composed(composed).draw(in: rect)
    }

    // MARK: The keyboard

    override func willType() { settleFocused() }
    override func takes(_ key: Key) -> Bool {
        if scrollsPDF(key) { return true }
        guard screen?.view?.focused == true, let keys else { return false }
        // A digit may end a tab's number (`M-1` then `6`), which only the
        // server knows; one that doesn't it lets go.
        let isDigit = if case .char("0"..."9") = key.code { key.mods == Mods() && !work.isTyping } else { false }
        let isWorkspaces = isKeyAwaited || isDigit || keys.isWorkspaces(key)
        isKeyAwaited = !isKeyAwaited && keys.starts.contains(key.normalized)
        if !isWorkspaces { work.press(key) }
        return !isWorkspaces
    }

    override func paste(_ sender: Any?) {
        // Which the server would take for the pane's under the view.
        if screen?.view?.focused == true, boxes?.isBlocking != true {
            NSPasteboard.general.string(forType: .string).map(work.paste)
            return
        }
        super.paste(sender)
    }

    /// The chosen PDF's pages, which only the app has, move by its keys.
    private func scrollsPDF(_ key: Key) -> Bool {
        guard let held = looks?.held, let chosen = held.chosen, boxes?.isBlocking == false,
            held.items.indices.contains(chosen), held.items[chosen].pdf
        else { return false }
        return pdfScroller.press(key, at: chosen, isAlone: held.items.count == 1)
    }

    /// Only easy mode has something to cut, and takes the key itself.
    @objc func cut(_ sender: Any?) {
        sendKey(.key(Key(.char("x"), Mods(shift: true, alt: true, ctrl: true))))
    }

    @objc func copy(_ sender: Any?) { send(.copy) }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(paste): NSPasteboard.general.string(forType: .string) != nil
        case #selector(cut): screen?.easy == true
        default: true
        }
    }

    /// Puts the pane with the keys back on whole rows, as the server has it,
    /// since a key may select or search in it; one beside it stays.
    func settleFocused() {
        for (pane, view) in scrolled where view.tint == nil { endScroll(pane) }
    }

    // MARK: Drops

    /// The pane a drop would be typed into: none under a box or a view of
    /// the app's own, which would hide it.
    private func target(of drag: NSDraggingInfo) -> Int? {
        let point = convert(drag.draggingLocation, from: nil)
        if boxes?.isBlocking == true || workArea?.contains(point) == true { return nil }
        let area = pane(at: point)
        return area.flatMap { $0.covered ? nil : $0.pane }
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
        drop(dropped, pane)
        return true
    }

    // MARK: The mouse

    private func pane(at point: NSPoint) -> PaneArea? {
        screen?.panes.first { rect($0.x, $0.y, $0.cols, $0.rows).contains(point) }
    }

    private func mouse(_ kind: Mouse.Kind, _ button: Mouse.Button, _ event: NSEvent) -> Mouse {
        let point = convert(event.locationInWindow, from: nil)
        let metrics = painter.metrics
        let place = { (at: CGFloat, size: CGFloat, count: Int) in
            min(max(Int((at / size).rounded(.down)), 0), max(count - 1, 0))
        }
        var row = place(point.y - bar, metrics.height, cells.rows.count)
        if let area = pane(at: point), let view = scrolled[area.pane], !view.isHidden {
            row = area.y + view.row(at: convert(point, to: view).y)
        }
        return Mouse(
            kind, button, col: place(point.x, metrics.width, cells.cols), row: row,
            mods: KeyMap.mods(of: event.modifierFlags))
    }

    private func isOnBar(_ event: NSEvent) -> Bool {
        convert(event.locationInWindow, from: nil).y < bar
    }

    /// What a title bar does with a press, which this view, under it, gets
    /// instead: a drag moves the window, and a double-click does what System
    /// Settings says.
    private func pressBar(_ event: NSEvent) {
        guard event.clickCount == 2 else {
            window?.performDrag(with: event)
            return
        }
        switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
        case "None": break
        case "Minimize": window?.performMiniaturize(nil)
        default: window?.performZoom(nil)
        }
    }

    private func press(_ button: Mouse.Button, _ event: NSEvent) {
        if isOnBar(event) {
            if button == .left { pressBar(event) }
            return
        }
        if isOnWork(event) { return }
        commitComposed()
        let mouse = mouse(.press, button, event)
        let area = pane(at: convert(event.locationInWindow, from: nil))
        if event.modifierFlags.contains(.command), button == .left,
            let url = cells.link(atCol: mouse.col, row: mouse.row, in: area).flatMap(WebLink.url)
        {
            openLink(url, area?.pane)
            return
        }
        if let area { endScroll(area.pane) }
        lastMove = mouse
        held.insert(button)
        send(.mouse(mouse))
    }

    private func release(_ button: Mouse.Button, _ event: NSEvent) {
        guard held.remove(button) != nil else { return }
        send(.mouse(mouse(.release, button, event)))
    }

    /// Sent once for each cell it comes to.
    private func move(_ kind: Mouse.Kind, _ button: Mouse.Button, _ event: NSEvent) {
        if kind == .drag ? !held.contains(button) : isOnBar(event) || isOnWork(event) { return }
        let mouse = mouse(kind, button, event)
        if let lastMove, (lastMove.col, lastMove.row) == (mouse.col, mouse.row) { return }
        lastMove = mouse
        send(.mouse(mouse))
    }

    override func mouseDown(with event: NSEvent) { press(.left, event) }
    override func mouseUp(with event: NSEvent) { release(.left, event) }
    override func mouseDragged(with event: NSEvent) { move(.drag, .left, event) }
    override func rightMouseDown(with event: NSEvent) { press(.right, event) }
    override func rightMouseUp(with event: NSEvent) { release(.right, event) }
    override func rightMouseDragged(with event: NSEvent) { move(.drag, .right, event) }
    override func otherMouseDown(with event: NSEvent) { press(.middle, event) }
    override func otherMouseUp(with event: NSEvent) { release(.middle, event) }
    override func otherMouseDragged(with event: NSEvent) { move(.drag, .middle, event) }
    override func mouseMoved(with event: NSEvent) { move(.move, .none, event) }

    override func cursorUpdate(with event: NSEvent) { pointer.set() }

    private func isUnderMouse(_ window: NSWindow) -> Bool {
        bounds.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil))
    }

    /// The pointer a CSS name is.
    private func cursor(named name: String) -> NSCursor {
        switch name {
        case "text": return .iBeam
        case "pointer": return .pointingHand
        case "ew-resize": return .resizeLeftRight
        case "ns-resize": return .resizeUpDown
        default: return .arrow
        }
    }

    /// A pane the server scrolls follows the trackpad a pixel at a time; any
    /// other place, and a mouse's wheel, goes a notch at a time, as from a
    /// terminal.
    override func scrollWheel(with event: NSEvent) {
        if isOnWork(event) { return }
        let isOneOff = event.phase.isEmpty && event.momentumPhase.isEmpty
        if event.phase.contains(.began) || isOneOff {
            let area = pane(at: convert(event.locationInWindow, from: nil))
            let isSmooth = event.hasPreciseScrollingDeltas && area?.scrolls == true && area?.covered == false
            gesturePane = isSmooth ? area?.pane : nil
            if !isOneOff { wheel = .zero }
        }
        guard let pane = gesturePane else { return notches(event) }
        let rows = event.scrollingDeltaY / painter.metrics.height
        if let view = scrolled[pane] {
            view.move(back: rows)
        } else if rows > 0 || rows < 0 && scrolledBack.contains(pane) {
            startScroll(pane)?.move(back: rows)
        }
    }

    private func startScroll(_ pane: Int) -> ScrolledPaneView? {
        guard let area = screen?.panes.first(where: { $0.pane == pane }), area.scrolls,
            !area.covered
        else { return nil }
        let view = ScrolledPaneView(area: area, painter: painter) { [weak self] rows in
            self?.send(.scroll(pane: pane, rows: rows))
        }
        view.cameToLive = { [weak self] in self?.endScroll(pane) }
        view.tint = cells.tint(of: area)
        view.frame = rect(area.x, area.y, area.cols, area.rows)
        addSubview(view)
        scrolled[pane] = view
        return view
    }

    private func notches(_ event: NSEvent) {
        let metrics = painter.metrics
        let most = 10.0
        if event.hasPreciseScrollingDeltas {
            wheel.width += event.scrollingDeltaX / metrics.width
            wheel.height += event.scrollingDeltaY / metrics.height
        } else {
            // A notch of a mouse's wheel may come as less than a line.
            let whole = { (delta: CGFloat) in delta.rounded(.awayFromZero) }
            wheel = CGSize(width: whole(event.scrollingDeltaX), height: whole(event.scrollingDeltaY))
        }
        let down = wheel.height.rounded(.towardZero), across = wheel.width.rounded(.towardZero)
        wheel = CGSize(width: wheel.width - across, height: wheel.height - down)
        for _ in 0..<Int(min(abs(down), most)) {
            send(.mouse(mouse(.press, down > 0 ? .wheelUp : .wheelDown, event)))
        }
        for _ in 0..<Int(min(abs(across), most)) {
            send(.mouse(mouse(.press, across > 0 ? .wheelLeft : .wheelRight, event)))
        }
    }
}
