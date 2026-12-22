import AppKit
import SwitchboardKit

/// The workspace as the server composed it, drawn natively: its cells in
/// your font, its pictures as images at the display's scale, a pane's
/// history at any pixel; and what you type and point at, sent as it is.
/// What is shown and what a key does is the server's to say.
final class WorkspaceView: NSView, NSMenuItemValidation, NSFontChanging {
    var send: (ToServer) -> Void = { _ in }
    /// Opens a link from a pane.
    var openLink: (URL, Int?) -> Void = { _, _ in }
    /// Types what was dropped on a pane into it.
    var drop: (Dropped, Int) -> Void = { _, _ in }

    private(set) var painter: CellPainter
    private var cells = Cells()
    private var screen: Screen?
    private var pictures: [UInt64: CGImage] = [:]
    private var pages: [Int: Page] = [:]
    /// The panes at a place between two rows, over the screen's cells.
    private var scrolled: [Int: ScrolledPaneView] = [:]
    /// The panes the server has scrolled back.
    private var scrolledBack: Set<Int> = []
    private let pageView = PageView()

    /// How the keys are pressed, once the server has said.
    private var keys: KeyTable?
    /// What the text input is composing, the key it was given, and whether
    /// it made anything of it (TextInput.swift).
    var composed = ""
    var composing: NSEvent?
    var isTaken = false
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

    init() {
        painter = CellPainter(font: FontChoice.current, scale: 2, theme: .dark)
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        clipsToBounds = true
        pageView.isHidden = true
        pageView.open = { [weak self] in self?.openLink($0, $1) }
        addSubview(pageView)
        registerForDraggedTypes(Dropped.types)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    // MARK: What the server sends

    func take(_ message: FromServer) {
        switch message {
        case .screen(let screen): show(screen)
        case .history(let history): show(history)
        case .picture(let key, let width, let height, let pixels):
            pictures[key] = image(width: width, height: height, pixels: pixels)
            for placed in screen?.pictures ?? [] where placed.key == key {
                setNeedsDisplay(rect(placed.x, placed.y, placed.cols, placed.rows))
            }
        case .forget(let keys):
            for key in keys { pictures[key] = nil }
        case .page(let tab, let page):
            pages[tab] = page
            placePage()
        case .pointer(let name):
            pointer = cursor(named: name)
            if let window, window.isKeyWindow, isUnderMouse(window) { pointer.set() }
        case .clipboard(let text):
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        case .file(let name, let bytes): open(bytes, name)
        case .keys(let table): keys = table
        case .commands, .output, .exit, .hello, .notice, .waiting, .preview, .spotlight,
            .tabsChanged, .other:
            break
        }
    }

    /// Forgets all a server sent, before attaching to one again.
    func clear() {
        (cells, screen, pictures, pages) = (Cells(), nil, [:], [:])
        (scrolledBack, lastMove, sentSize) = ([], nil, nil)
        (composed, keys) = ("", nil)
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

    private func image(width: Int, height: Int, pixels: Data) -> CGImage? {
        guard width > 0, height > 0, pixels.count >= width * height * 4,
            let provider = CGDataProvider(data: pixels as CFData),
            let space = CGColorSpace(name: CGColorSpace.sRGB)
        else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: width * 4, space: space,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: provider,
            decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// Opens a PDF `switchboard look` showed in the desktop's viewer.
    private func open(_ bytes: Data, _ name: String) {
        let folder = FileManager.default.temporaryDirectory.appending(path: "look-\(UUID())")
        let file = folder.appending(path: (name as NSString).lastPathComponent)
        guard file.pathExtension.lowercased() == "pdf" else { return }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try bytes.write(to: file)
            NSWorkspace.shared.open(file)
        } catch {
            NSAlert(error: error).runModal()
        }
    }

    private func placePage() {
        guard let screen, let page = screen.tab.flatMap({ pages[$0] }),
            let area = screen.panes.first(where: { $0.pane == page.pane }), !area.covered,
            area.rows > 1
        else {
            pageView.isHidden = true
            return
        }
        // Its first row is the browser view's header.
        pageView.frame = rect(area.x, area.y + 1, area.cols, area.rows - 1)
        pageView.show(page, background: painter.theme.background)
        pageView.isHidden = false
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
        for placed in screen?.pictures ?? [] { draw(placed, context) }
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
    private var hasKeys: Bool { window?.isKeyWindow == true }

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

    private func draw(_ placed: Placed, _ context: CGContext) {
        let shown = rect(placed.x, placed.y, placed.cols, placed.rows)
        guard needsToDraw(shown), let picture = pictures[placed.key], placed.from.count == 2,
            placed.of.count == 2
        else { return }
        var box = rect(
            placed.x - placed.from[0], placed.y - placed.from[1], placed.of[0], placed.of[1])
        if !placed.stretched {
            let size = CGSize(width: picture.width, height: picture.height)
            let fit = min(box.width / size.width, box.height / size.height)
            box = box.insetBy(
                dx: (box.width - size.width * fit) / 2, dy: (box.height - size.height * fit) / 2)
        }
        context.saveGState()
        context.clip(to: shown)
        context.interpolationQuality = .high
        // An image is drawn with y growing up.
        context.translateBy(x: box.minX, y: box.maxY)
        context.scaleBy(x: 1, y: -1)
        context.draw(picture, in: CGRect(origin: .zero, size: box.size))
        context.restoreGState()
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

    /// The window took or lost the keys.
    func focusChanged() {
        if !hasKeys { commitComposed() }
        send(.focus(hasKeys))
        isCursorOn = true
        redrawCursor(cursor)
        startBlinking()
    }

    // MARK: The keyboard

    private func press(of event: NSEvent) -> KeyMap.Press {
        KeyMap.press(for: event, keys: keys, isEasy: screen?.easy == true)
    }

    override func keyDown(with event: NSEvent) {
        let press = press(of: event)
        if press == .mac { return super.keyDown(with: event) }
        NSCursor.setHiddenUntilMouseMoves(true)
        // What is being composed has every key until it is done.
        if press == .text || hasMarkedText() { return compose(event) }
        sendKey(press)
    }

    func sendKey(_ press: KeyMap.Press) {
        settleFocused()
        switch press {
        case .key(let key): send(.key(key))
        case .program(let key): send(.program(key))
        case .text, .mac: break
        }
    }

    /// The keys macOS would take for a control or a menu: any with Ctrl, a
    /// function key, and Cmd's but for those left to it.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let press = press(of: event)
        let isCommand = event.modifierFlags.contains(.command)
        var isOurs = event.modifierFlags.contains(.control)
        if case .key(let key) = press, case .function = key.code { isOurs = true }
        guard isCommand ? press != .mac : isOurs, window?.firstResponder === self else {
            return super.performKeyEquivalent(with: event)
        }
        if isCommand {
            commitComposed()
            sendKey(press)
        } else {
            keyDown(with: event)
        }
        return true
    }

    /// Only easy mode has something to cut, and takes the key itself.
    @objc func cut(_ sender: Any?) {
        sendKey(.key(Key(.char("x"), Mods(shift: true, alt: true, ctrl: true))))
    }

    @objc func copy(_ sender: Any?) { send(.copy) }

    @objc func paste(_ sender: Any?) {
        guard let text = NSPasteboard.general.string(forType: .string) else { return }
        commitComposed()
        settleFocused()
        send(.paste(text))
    }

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

    /// The pane a drop would be typed into: none under a box, which would
    /// hide it.
    private func target(of drag: NSDraggingInfo) -> Int? {
        let area = pane(at: convert(drag.draggingLocation, from: nil))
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
        if kind == .drag ? !held.contains(button) : isOnBar(event) { return }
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
