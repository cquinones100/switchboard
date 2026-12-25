import AppKit
import SwitchboardKit

/// What a pane's screen asks of the window it is in.
protocol PaneHost: AnyObject {
    var painter: CellPainter { get }
    var pictures: Pictures { get }
    var placedPictures: Set<Core.PictureId> { get }
    var pasteboard: NSPasteboard { get }
    var client: CoreClient? { get }
    /// Whether the app's windows have the keys.
    var hasKeys: Bool { get }
    /// What is being composed, when it is typed in this pane.
    func composed(in pane: Core.PaneId) -> String
    /// A pane was clicked, which gives it the keys.
    func pressed(_ pane: Core.PaneId)
    func openLink(_ url: URL, from pane: Core.PaneId)
    func menu(for pane: Core.PaneId) -> NSMenu
}

/// A pane's screen, drawn from its cells: the pictures in it, the cursor, and
/// what the app does itself with a program that leaves it the mouse, which is
/// to scroll its history a pixel at a time and to select and copy its text.
final class PaneGridView: NSView, Pointed {
    let pane: Core.PaneId
    private unowned let host: PaneHost
    private(set) var text: PaneText?
    private let bar = ScrollBar()
    /// Whether the pane has the keys.
    var isFocused = false { didSet { if isFocused != oldValue { keysChanged() } } }

    private(set) var selection: Selection? { didSet { if selection != oldValue { needsDisplay = true } } }
    private(set) var copyMode: CopyMode?
    private var dragging: Timer?
    private var isReading = false
    /// The rows last asked for, which are asked for again only once the
    /// screen has changed.
    private var asked: Range<Int>?

    private var isCursorOn = true
    private var blinking: Timer?

    /// What was scrolled and is short of a row, in rows and columns.
    private var wheel = CGSize.zero
    private var lastMove: Mouse?
    /// The buttons whose press the program was sent, so the rest of one that
    /// wasn't isn't either.
    private var held: Set<Mouse.Button> = []

    init(pane: Core.PaneId, host: PaneHost) {
        (self.pane, self.host) = (pane, host)
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        clipsToBounds = true
        bar.isHidden = true
        bar.dragged = { [weak self] share in self?.scrollByHand { $0.move(to: share) } }
        addSubview(bar)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private var metrics: CellMetrics { host.painter.metrics }

    /// The cells it has room for.
    var size: (cols: Int, rows: Int) {
        let size = metrics.grid(in: bounds.size)
        return (max(size.cols, 1), max(size.rows, 1))
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        bar.frame = NSRect(
            x: bounds.maxX - ScrollBar.width, y: 0, width: ScrollBar.width, height: bounds.height)
        needsDisplay = true
    }

    // MARK: What it shows

    /// The pane's screen, of which `rows` changed.
    func take(_ grid: PaneGrid, _ rows: IndexSet) {
        let before = text
        if text == nil { text = PaneText(grid) } else { text?.take(grid) }
        asked = nil
        keepSelection(from: before)
        askPictures()
        guard let text, text.isLive, before?.isLive == true, before?.grid.cols == grid.cols,
            before?.grid.rows == grid.rows
        else { return refresh() }
        for row in rows { setNeedsDisplay(rect(0, row, grid.cols, 1)) }
        if before?.grid.cursor != grid.cursor {
            isCursorOn = true
            for cursor in [before?.grid.cursor, grid.cursor].compactMap({ $0 }) {
                setNeedsDisplay(rect(0, cursor.row, grid.cols, 1))
            }
            if let cursor = grid.cursor { lastCursor = (cursor.col, cursor.row) }
            startBlinking()
        }
        if before?.grid.pictures != grid.pictures {
            for placed in (before?.grid.pictures ?? []) + grid.pictures {
                setNeedsDisplay(rect(placed.col, placed.row, placed.cols, placed.rows))
            }
        }
    }

    /// Lets go of a selection whose text another took the place of.
    private func keepSelection(from before: PaneText?) {
        guard let before, let text else { return }
        if let selected = copyMode?.selection(in: before), text.differs(from: before, in: selected) {
            copyMode?.deselect()
            Beep.play()
        }
        guard let selection, copyMode == nil, dragging == nil else { return }
        if text.differs(from: before, in: selection) { self.selection = nil }
    }

    private func askPictures() {
        guard let client = host.client, let text else { return }
        let placed = Set(text.grid.pictures.map(\.picture))
        if placed.isEmpty { return }
        host.pictures.ask(for: placed, keeping: host.placedPictures, client) { [weak self] _ in
            self?.needsDisplay = true
        }
    }

    /// Draws it all again, once what changed is no one row, and reads what is
    /// in view of the history.
    func refresh() {
        needsDisplay = true
        guard let text else { return }
        if let cursor = text.grid.cursor { lastCursor = (cursor.col, cursor.row) }
        bar.color = host.painter.theme.text
        bar.isHidden = text.isLive
        bar.shown = Double(text.grid.rows) / Double(max(text.total, 1))
        bar.fraction = text.grid.history == 0 ? 1 : text.position / Double(text.grid.history)
        startBlinking()
        read()
    }

    private func read() {
        guard !isReading, let wanted = text?.wanted, wanted != asked, let client = host.client else {
            return
        }
        (isReading, asked) = (true, wanted)
        client.history(of: pane, wanted) { [weak self] take in
            guard let self else { return }
            isReading = false
            let before = text
            if text != nil { take(&text!) }
            keepSelection(from: before)
            needsDisplay = true
            read()
        }
    }

    func scroll(_ move: (inout PaneText) -> Void) {
        guard text != nil else { return }
        move(&text!)
        refresh()
    }

    /// Scrolls with the wheel or the bar, copy mode's cursor staying among the
    /// rows in view.
    private func scrollByHand(_ move: (inout PaneText) -> Void) {
        scroll(move)
        guard let text, copyMode != nil else { return }
        copyMode!.hold(in: text)
        refresh()
    }

    /// Back to the live rows with nothing selected, since something is about
    /// to be typed.
    func settle() {
        if text?.isLive == false { scroll { $0.goLive() } }
        selection = nil
    }

    /// The connection its rows were being read over has gone.
    func forgetReading() { (isReading, asked) = (false, nil) }

    // MARK: Drawing

    /// The rectangle some cells of the live screen fill.
    private func rect(_ x: Int, _ y: Int, _ cols: Int, _ rows: Int) -> NSRect {
        NSRect(
            x: CGFloat(x) * metrics.width, y: CGFloat(y) * metrics.height,
            width: CGFloat(cols) * metrics.width, height: CGFloat(rows) * metrics.height)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let painter = host.painter
        context.setFillColor(painter.theme.background.cgColor)
        context.fill(bounds)
        guard let text else { return }
        let top = Int(text.position.rounded(.down))
        let offset = metrics.snapped((text.position - Double(top)) * metrics.height)
        for line in 0...text.grid.rows {
            guard let cells = text.line(top + line)?.cells else { continue }
            let at = rect(0, line, cells.count, 1).offsetBy(dx: 0, dy: -offset)
            if needsToDraw(at) { painter.draw(marked(cells, top + line), at: at.origin, in: context) }
        }
        if text.isLive {
            for placed in text.grid.pictures
            where needsToDraw(rect(placed.col, placed.row, placed.cols, placed.rows)) {
                host.pictures.draw(placed, in: context, rect: rect)
            }
            drawThinCursor(context)
        }
        drawComposed()
        drawCopyModesLine()
    }

    /// What copy mode asks or says, over the last row.
    private func drawCopyModesLine() {
        guard let text, let line = copyMode?.line else { return }
        let top = CGFloat(text.grid.rows - 1) * metrics.height
        let rect = NSRect(x: 0, y: top, width: bounds.width, height: bounds.height - top)
        host.painter.theme.background.nsColor.setFill()
        rect.fill()
        let words = NSMutableAttributedString(attributedString: host.painter.composed(line))
        words.removeAttribute(.underlineStyle, range: NSRange(location: 0, length: words.length))
        words.draw(in: rect)
    }

    /// A row with what is selected of it and the cursor on it marked.
    private func marked(_ cells: [Cell], _ row: Int) -> [Cell] {
        var cells = cells
        let theme = host.painter.theme
        let paint = { (rgb: RGB) in CellColor.rgb(rgb.red, rgb.green, rgb.blue) }
        let selected = copyMode?.selection(in: text!) ?? selection
        for col in selected?.cols(in: row, of: cells.count) ?? 0..<0 {
            cells[col].attributes.subtract(.reversed)
            cells[col].bg = theme.isLight ? .rgb(179, 215, 255) : .rgb(48, 79, 120)
        }
        var block: Int?
        if let copyMode {
            block = copyMode.cursor.row == row ? copyMode.cursor.col : nil
        } else if let text, text.isLive, let cursor, isBlock(cursor), host.hasKeys, isCursorOn,
            text.grid.history + cursor.row == row
        {
            block = cursor.col
        }
        if let block, cells.indices.contains(block) {
            cells[block].attributes.subtract([.reversed, .dim])
            (cells[block].fg, cells[block].bg) = (paint(theme.background), paint(theme.text))
        }
        return cells
    }

    /// The program's cursor, while the pane has the keys.
    private var cursor: Core.Cursor? { isFocused && copyMode == nil ? text?.grid.cursor : nil }
    private var lastCursor = (x: 0, y: 0)

    private func isBlock(_ cursor: Core.Cursor) -> Bool {
        cursor.shape == .block || cursor.shape == .standard
    }

    private func drawThinCursor(_ context: CGContext) {
        guard let cursor, isCursorOn || !host.hasKeys else { return }
        let cell = rect(cursor.col, cursor.row, 1, 1)
        let color = host.painter.theme.text.cgColor
        let thin = max(1, metrics.snapped(cell.width / 8))
        context.setFillColor(color)
        if !host.hasKeys {
            // An outline while another app has the keys.
            context.setStrokeColor(color)
            context.stroke(cell.insetBy(dx: 0.5, dy: 0.5), width: 1)
        } else if cursor.shape == .bar {
            context.fill(CGRect(x: cell.minX, y: cell.minY, width: thin, height: cell.height))
        } else if cursor.shape == .underline {
            context.fill(CGRect(x: cell.minX, y: cell.maxY - thin, width: cell.width, height: thin))
        }
    }

    private func startBlinking() {
        blinking?.invalidate()
        blinking = nil
        guard cursor?.blinks == true, host.hasKeys else { return }
        blinking = .scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            guard let self, let cursor else { return }
            isCursorOn.toggle()
            setNeedsDisplay(rect(0, cursor.row, text?.grid.cols ?? 0, 1))
        }
    }

    /// The pane or the app took or lost the keys.
    func keysChanged() {
        isCursorOn = true
        needsDisplay = true
        startBlinking()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            blinking?.invalidate()
            dragging?.invalidate()
            (blinking, dragging) = (nil, nil)
        }
    }

    /// Where what is composed is drawn: at the cursor, or where it last was
    /// while the program hides it, moved left to fit the pane.
    var composedRect: NSRect {
        let at = rect(lastCursor.x, lastCursor.y, 1, 1)
        let width = host.painter.composed(host.composed(in: pane)).size().width.rounded(.up)
        let x = max(0, min(at.minX, bounds.width - width))
        return NSRect(x: x, y: at.minY, width: max(width, at.width), height: at.height)
    }

    private func drawComposed() {
        let composed = host.composed(in: pane)
        if composed.isEmpty { return }
        let rect = composedRect
        host.painter.theme.background.nsColor.setFill()
        rect.fill()
        host.painter.composed(composed).draw(in: rect)
    }

    // MARK: Copying

    var hasSelection: Bool { selection != nil || copyMode?.selection(in: text!) != nil }

    /// Copies what is selected, once the rows of it in the history are read.
    func copySelection() {
        guard let text, let selected = copyMode?.selection(in: text) ?? selection else { return }
        readAll(of: selected, in: text) { [weak self] whole in
            // Better none than some of it.
            whole.missing(for: selected).isEmpty ? self?.keep(whole.text(of: selected)) : Beep.play()
        }
    }

    /// Reads the rows of the history a selection holds, then goes on, or else
    /// when they were numbered again meanwhile.
    private func readAll(
        of rows: Selection, in text: PaneText, else renumbered: @escaping () -> Void = Beep.play,
        then: @escaping (PaneText) -> Void
    ) {
        var missing = text.missing(for: rows)
        guard !missing.isEmpty, let client = host.client else { return then(text) }
        var whole = text
        func next() {
            guard let some = missing.first else {
                return self.text?.renumberings == text.renumberings ? then(whole) : renumbered()
            }
            missing.removeFirst()
            client.history(of: pane, some) { take in
                take(&whole)
                next()
            }
        }
        next()
    }

    /// Reads the whole history, then goes on: again when its rows were
    /// numbered again meanwhile, as a resize does.
    private func readAll(tries: Int = 3, then: @escaping (PaneText) -> Void) {
        guard let text else { return }
        var all = Selection(at: .init(row: 0, col: 0), by: .character, in: text)
        all.extend(to: .init(row: text.total - 1, col: 0), in: text)
        let again = { [weak self] in tries > 1 ? self?.readAll(tries: tries - 1, then: then) : Beep.play() }
        readAll(of: all, in: text, else: { again() }, then: then)
    }

    /// Copy mode on the last match of some words, selected.
    func find(_ words: String) {
        readAll { [weak self] whole in
            guard let self, let found = CopyMode(on: words, in: whole) else { return Beep.play() }
            selection = nil
            copyMode = found
            showCursor()
        }
    }

    private func search(_ pattern: String, isDown: Bool) {
        readAll { [weak self] whole in
            guard let self, copyMode != nil else { return }
            copyMode?.search(pattern, isDown: isDown, in: whole)
            showCursor()
        }
    }

    /// Scrolls to copy mode's cursor.
    private func showCursor() {
        guard let row = copyMode?.cursor.row else { return }
        scroll { $0.reveal(row) }
    }

    private func keep(_ text: String) {
        if text.isEmpty { return }
        host.pasteboard.clearContents()
        host.pasteboard.setString(text, forType: .string)
    }

    func startCopyMode() {
        guard let text else { return }
        selection = nil
        copyMode = CopyMode(in: text)
        refresh()
    }

    /// Whether copy mode took a key, which all but the `M-` ones are its.
    func copyModeTakes(_ key: Key) -> Bool {
        guard let text, copyMode != nil else { return false }
        switch copyMode!.press(key, in: text) {
        case .nothing: break
        case .moved: showCursor()
        case .scroll(let rows):
            scroll { $0.move(back: rows) }
            copyMode!.hold(in: self.text!)
        case .search(let pattern, let isDown): search(pattern, isDown: isDown)
        case .copy:
            copySelection()
            leaveCopyMode()
        case .leave: leaveCopyMode()
        }
        return true
    }

    /// Whether copy mode took what is pasted, which else ends it.
    func copyModeTakes(pasted text: String) -> Bool {
        guard copyMode != nil else { return false }
        if copyMode!.paste(text) {
            needsDisplay = true
            return true
        }
        leaveCopyMode()
        return false
    }

    private func leaveCopyMode() {
        copyMode = nil
        scroll { $0.goLive() }
    }

    // MARK: The mouse

    /// The cell of the screen under a point of the window.
    private func cell(_ point: NSPoint) -> (col: Int, row: Int) {
        let point = convert(point, from: nil)
        let place = { (at: CGFloat, size: CGFloat, count: Int) in
            min(max(Int((at / size).rounded(.down)), 0), max(count - 1, 0))
        }
        let grid = text?.grid
        return (
            place(point.x, metrics.width, grid?.cols ?? 1), place(point.y, metrics.height, grid?.rows ?? 1)
        )
    }

    /// The row and the column under it wherever the pane is scrolled to.
    private func place(_ event: NSEvent) -> Selection.Place { place(event.locationInWindow) }

    private func place(_ point: NSPoint) -> Selection.Place {
        let y = convert(point, from: nil).y
        let row = ((text?.position ?? 0) + y / metrics.height).rounded(.down)
        let last = max((text?.total ?? 1) - 1, 0)
        return Selection.Place(row: min(max(Int(row), 0), last), col: cell(point).col)
    }

    /// Whether the program has the mouse: with Shift, or scrolled back, it is
    /// the app's.
    private func isPrograms(_ held: NSEvent.ModifierFlags) -> Bool {
        guard let text, text.isLive, copyMode == nil else { return false }
        return text.grid.takesMouse && !held.contains(.shift)
    }

    /// Whether a click with Control held is the right button's.
    private func isRightClick(_ held: NSEvent.ModifierFlags) -> Bool {
        held.contains(.control) && !isPrograms(held)
    }

    /// The link a click there opens.
    private func link(at point: NSPoint, _ held: NSEvent.ModifierFlags) -> URL? {
        guard held.contains(.command), !isRightClick(held) else { return nil }
        return text?.link(at: place(point)).flatMap(WebLink.url)
    }

    private func give(_ kind: Mouse.Kind, _ button: Mouse.Button, _ event: NSEvent) {
        let at = cell(event.locationInWindow)
        let mouse = Mouse(
            kind, button, col: at.col, row: at.row, mods: KeyMap.mods(of: event.modifierFlags))
        let isPlaceAlone = kind == .move || kind == .drag
        if isPlaceAlone, let lastMove, (lastMove.col, lastMove.row) == (mouse.col, mouse.row) { return }
        lastMove = mouse
        host.client?.give(mouse, to: pane)
    }

    private func press(_ button: Mouse.Button, _ event: NSEvent) {
        host.pressed(pane)
        if button == .left, let url = link(at: event.locationInWindow, event.modifierFlags) {
            return host.openLink(url, from: pane)
        }
        if isPrograms(event.modifierFlags) {
            held.insert(button)
            return give(.press, button, event)
        }
        switch button {
        case .left: select(event)
        case .right: NSMenu.popUpContextMenu(host.menu(for: pane), with: event, for: self)
        default: break
        }
    }

    private func release(_ button: Mouse.Button, _ event: NSEvent) {
        if held.remove(button) != nil { return give(.release, button, event) }
        if button == .left {
            dragging?.invalidate()
            dragging = nil
        }
    }

    private func select(_ event: NSEvent) {
        guard let text else { return }
        if copyMode != nil { leaveCopyMode() }
        let at = place(event)
        // Where a program has the mouse, Shift is what selects at all.
        let extends = event.modifierFlags.contains(.shift) && !text.grid.takesMouse
        if extends, selection != nil {
            selection?.extend(to: at, in: text)
        } else if event.clickCount == 1 {
            // Nothing until it is dragged.
            selection = nil
            began = at
        } else {
            selection = Selection(at: at, by: event.clickCount == 2 ? .word : .line, in: text)
        }
    }

    /// Where a press that selects nothing yet was.
    private var began: Selection.Place?

    private func drag(_ event: NSEvent) {
        if held.contains(.left) { return give(.drag, .left, event) }
        guard let text, began != nil || selection != nil else { return }
        if let began {
            if selection == nil, place(event) != began {
                selection = Selection(at: began, by: .character, in: text)
                self.began = nil
            }
        }
        selection?.extend(to: place(event), in: text)
        // Past an edge it scrolls until the mouse comes back or lets go.
        let y = convert(event.locationInWindow, from: nil).y
        let past = y < 0 ? y : max(0, y - bounds.height)
        dragging?.invalidate()
        dragging = nil
        if past == 0 || selection == nil { return }
        dragging = .scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
            guard let self, self.text != nil else { return }
            scroll { $0.move(back: -(past / self.metrics.height).rounded(.awayFromZero)) }
            selection?.extend(to: place(event), in: self.text!)
        }
    }

    override func mouseDown(with event: NSEvent) {
        isRightClick(event.modifierFlags) ? press(.right, event) : press(.left, event)
    }
    override func mouseUp(with event: NSEvent) {
        began = nil
        release(.left, event)
    }
    override func mouseDragged(with event: NSEvent) { drag(event) }
    override func rightMouseDown(with event: NSEvent) { press(.right, event) }
    override func rightMouseUp(with event: NSEvent) { release(.right, event) }
    override func rightMouseDragged(with event: NSEvent) {
        if held.contains(.right) { give(.drag, .right, event) }
    }
    override func otherMouseDown(with event: NSEvent) { press(.middle, event) }
    override func otherMouseUp(with event: NSEvent) { release(.middle, event) }
    override func otherMouseDragged(with event: NSEvent) {
        if held.contains(.middle) { give(.drag, .middle, event) }
    }
    override func mouseMoved(with event: NSEvent) {
        if isPrograms(event.modifierFlags) { give(.move, .none, event) }
    }
    override func cursorUpdate(with event: NSEvent) {
        cursor(at: event.locationInWindow, event.modifierFlags)?.set()
    }

    func cursor(at point: NSPoint, _ held: NSEvent.ModifierFlags) -> NSCursor? {
        if link(at: point, held) != nil { return .pointingHand }
        return text?.grid.takesMouse == true ? .arrow : .iBeam
    }

    /// The rows a notch of a mouse's wheel scrolls.
    private static let notch = 3.0

    override func scrollWheel(with event: NSEvent) {
        guard let text else { return }
        if event.phase.contains(.began) { wheel = .zero }
        let isSmooth = event.hasPreciseScrollingDeltas
        let isArrows = text.isLive && copyMode == nil && text.grid.wheelAsArrows
        if !isPrograms(event.modifierFlags), !isArrows {
            let rows = isSmooth ? event.scrollingDeltaY / metrics.height
                : event.scrollingDeltaY.rounded(.awayFromZero) * Self.notch
            if rows != 0 { scrollByHand { $0.move(back: rows) } }
            return
        }
        // A notch of a mouse's wheel may come as less than a line.
        let taken = { (delta: CGFloat, size: CGFloat) in
            isSmooth ? delta / size : delta.rounded(.awayFromZero)
        }
        wheel.width += taken(event.scrollingDeltaX, metrics.width)
        wheel.height += taken(event.scrollingDeltaY, metrics.height)
        let down = wheel.height.rounded(.towardZero), across = wheel.width.rounded(.towardZero)
        wheel = CGSize(width: wheel.width - across, height: wheel.height - down)
        let most = 10.0
        for _ in 0..<Int(min(abs(down), most)) {
            if isArrows {
                for _ in 0..<(isSmooth ? 1 : Int(Self.notch)) {
                    host.client?.give(Key(.named(down > 0 ? "Up" : "Down"), Mods()), to: pane)
                }
            } else {
                give(.press, down > 0 ? .wheelUp : .wheelDown, event)
            }
        }
        for _ in 0..<Int(min(abs(across), most)) where !isArrows {
            give(.press, across > 0 ? .wheelLeft : .wheelRight, event)
        }
    }
}
