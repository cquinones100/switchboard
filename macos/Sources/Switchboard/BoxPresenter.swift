import AppKit
import SwiftUI
import SwitchboardKit

/// Puts the boxes the server has up over one of the app's windows: a menu
/// opened from a place as a popover beside it, a question as a sheet, the
/// rest in the window's middle. What a key does in one is the server's, so
/// each hands on what is typed; a click outside closes the one on top.
final class BoxPresenter {
    private enum Holder {
        case popover(NSPopover, KeyView)
        case sheet(NSWindow, KeyView)
        case card(NSView, KeyView)
        case cells(CellsView)
    }

    private let name: WindowName
    private unowned let container: NSView
    private let pictures: Pictures
    private let typing: Typing
    private let painter: () -> CellPainter
    /// The rectangle a cell clicked fills, and where a menu opened by a key
    /// belongs, if anywhere.
    private let place: ([Int]) -> NSRect
    private let anchor: () -> NSRect?
    private var holders: [UInt64: Holder] = [:]
    private var shown: [Box] = []
    private lazy var shield = Shield { [weak self] in self?.pressedOutside() }
    private var monitor: Any?
    private var observer: Any?
    private var lastClick: (place: NSPoint, at: TimeInterval)?

    init(
        _ name: WindowName, over container: NSView, pictures: Pictures, typing: Typing,
        painter: @escaping () -> CellPainter, place: @escaping ([Int]) -> NSRect,
        anchor: @escaping () -> NSRect?
    ) {
        (self.name, self.container, self.pictures, self.typing) = (name, container, pictures, typing)
        (self.painter, self.place, self.anchor) = (painter, place, anchor)
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) {
            [weak self] event in
            if let self, let window = self.container.window, event.window === window {
                lastClick = (self.container.convert(event.locationInWindow, from: nil), event.timestamp)
            }
            return event
        }
        // Going back to a window with a sheet makes the sheet key, never the
        // window, and what is typed in it is this window's.
        observer = NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification, object: nil, queue: nil
        ) { [weak self] now in
            guard let self, owns(now.object as? NSWindow) else { return }
            typing.send(.front(self.name))
        }
    }

    deinit {
        monitor.map(NSEvent.removeMonitor)
        observer.map(NotificationCenter.default.removeObserver)
    }

    /// Whether a box has the window's keys and its mouse.
    var isBlocking: Bool { !shown.isEmpty }

    /// The box on top, when it leaves the keys to the window it is in.
    private var typedInto: ComposingBox? {
        switch shown.last.flatMap({ holders[$0.id] }) {
        case .card(_, let view): view
        case .cells(let view): view
        case .popover, .sheet, nil: nil
        }
    }

    /// Shows what is composed in the window at the cursor of its box, and
    /// gives where that is.
    func compose(_ text: String) { typedInto?.lent = text }
    var composedRect: NSRect? { typedInto.map { container.convert($0.lentRect, from: $0) } }

    /// Whether a window is one of the boxes'.
    func owns(_ window: NSWindow?) -> Bool {
        guard let window else { return false }
        return holders.values.contains {
            switch $0 {
            case .popover(_, let view), .sheet(_, let view): view.window === window
            case .card, .cells: false
            }
        }
    }

    func show(_ boxes: Boxes?) {
        let theme = painter().theme
        shown = (boxes?.shown ?? []).filter { box in
            guard box.window == name else { return false }
            if case .looks = box.what { return false }
            return box.what != .other
        }
        // One sheet shows at a time, and the box on top has the keys: a
        // question under another box comes back once that has closed.
        let isUnder = { (box: Box) in
            if case .question = box.what { box.id != self.shown.last?.id } else { false }
        }
        let up = Set(shown.filter { !isUnder($0) }.map(\.id))
        for (id, holder) in holders where !up.contains(id) {
            holders[id] = nil
            close(holder)
        }
        if shown.isEmpty {
            shield.removeFromSuperview()
            return
        }
        if shield.superview == nil {
            shield.frame = container.bounds
            shield.autoresizingMask = [.width, .height]
            container.addSubview(shield)
        }
        for box in shown where up.contains(box.id) { show(box, Look(theme: theme)) }
    }

    /// Puts the boxes in the window's middle back there, its size changed.
    func layOut() {
        for holder in holders.values {
            switch holder {
            case .card(let card, let view): center(card, view.wanted)
            case .cells(let view): center(view, view.wanted)
            case .popover, .sheet: break
            }
        }
    }

    private func show(_ box: Box, _ look: Look) {
        let act = { [typing] in typing.send(.act(box: box.id, $0)) }
        let view: any View
        switch box.what {
        case .menu(let menu): view = MenuBoxView(menu: menu, act: act)
        case .question(let question): view = QuestionView(question: question, act: act)
        case .list(let list): view = ListBoxView(list: list, act: act)
        case .message(let notice): view = NoticeView(notice: notice, act: act)
        case .cells(let cells): return show(cells, box.id)
        case .looks, .other: return
        }
        let holder = holders[box.id] ?? open(box)
        holders[box.id] = holder
        let content = AnyView(view)
        switch holder {
        case .popover(let popover, let host):
            host.show(content, look: look)
            popover.appearance = container.window?.appearance
            popover.contentSize = host.wanted
            if !popover.isShown { present(popover, box) }
            backdrop(of: popover, NSColor(look.box))
        case .sheet(let sheet, let host):
            host.show(content, look: look)
            sheet.setContentSize(host.wanted)
            if sheet.sheetParent == nil { container.window?.beginSheet(sheet) }
            sheet.makeFirstResponder(host)
        case .card(let card, let host):
            host.show(content.background(look.box), look: look)
            center(card, host.wanted)
        case .cells: break
        }
    }

    private func show(_ cells: CellsBox, _ id: UInt64) {
        if case .cells(let view) = holders[id] {
            view.show(cells)
            return center(view, view.wanted)
        }
        let view = CellsView(cells, painter: painter(), pictures: pictures) { [typing] in
            typing.send(.over(box: id, $0))
        }
        holders[id] = .cells(view)
        container.addSubview(view)
        center(view, view.wanted)
    }

    private func open(_ box: Box) -> Holder {
        if case .question = box.what {
            let sheet = NSWindow(
                contentRect: .zero, styleMask: [.titled, .fullSizeContentView], backing: .buffered,
                defer: false)
            sheet.titlebarAppearsTransparent = true
            sheet.isReleasedWhenClosed = false
            sheet.appearance = container.window?.appearance
            let host = KeyView(typing: typing)
            host.pages = true
            sheet.contentView = host
            return .sheet(sheet, host)
        }
        if case .menu = box.what, from(box) != nil {
            let popover = NSPopover()
            // The server says when it closes.
            popover.behavior = .applicationDefined
            popover.animates = false
            let host = KeyView(typing: typing)
            let holder = NSViewController()
            holder.view = host
            popover.contentViewController = holder
            return .popover(popover, host)
        }
        let host = KeyView(typing: typing, takesKeys: false)
        let card = Card(host)
        container.addSubview(card)
        return .card(card, host)
    }

    /// What a menu opens beside: the cell clicked, else the click just made,
    /// else what is chosen.
    private func from(_ box: Box) -> NSRect? {
        if let near = box.near, near.count == 2 { return place(near) }
        if let lastClick, ProcessInfo.processInfo.systemUptime - lastClick.at < 1 {
            return NSRect(origin: lastClick.place, size: NSSize(width: 1, height: 1))
        }
        return anchor()
    }

    private func present(_ popover: NSPopover, _ box: Box) {
        guard container.window != nil, let from = from(box) else { return }
        let seen = from.intersection(container.bounds)
        let at = seen.isEmpty ? NSRect(x: container.bounds.midX, y: container.bounds.midY, width: 1, height: 1) : seen
        popover.show(relativeTo: at, of: container, preferredEdge: .maxX)
    }

    /// Its color behind the whole of a popover, its arrow too.
    private func backdrop(of popover: NSPopover, _ color: NSColor) {
        guard let frame = popover.contentViewController?.view.superview else { return }
        let back = frame.subviews.first { $0 is Backdrop } ?? Backdrop(frame: frame.bounds)
        if back.superview == nil {
            back.wantsLayer = true
            back.autoresizingMask = [.width, .height]
            frame.addSubview(back, positioned: .below, relativeTo: nil)
        }
        back.layer?.backgroundColor = color.cgColor
    }

    private func center(_ view: NSView, _ size: NSSize) {
        let room = container.bounds
        let size = NSSize(
            width: min(size.width, room.width - 24), height: min(size.height, room.height - 24))
        view.frame = NSRect(
            x: ((room.width - size.width) / 2).rounded(), y: ((room.height - size.height) / 2).rounded(),
            width: size.width, height: size.height)
    }

    private func close(_ holder: Holder) {
        switch holder {
        case .popover(let popover, _): popover.close()
        case .sheet(let sheet, _):
            sheet.sheetParent?.endSheet(sheet)
            sheet.orderOut(nil)
        case .card(let card, _): card.removeFromSuperview()
        case .cells(let view): view.removeFromSuperview()
        }
    }

    private func pressedOutside() {
        if let top = shown.last { typing.send(.act(box: top.id, .close)) }
    }
}

private final class Backdrop: NSView {}

/// Over a window while a box is up: a press anywhere outside the box.
private final class Shield: NSView {
    private let pressed: () -> Void

    init(pressed: @escaping () -> Void) {
        self.pressed = pressed
        super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    override func mouseDown(with event: NSEvent) { pressed() }
    override func rightMouseDown(with event: NSEvent) { pressed() }
    override func scrollWheel(with event: NSEvent) {}
    override func resetCursorRects() { addCursorRect(bounds, cursor: .arrow) }
}

/// The rounded, shadowed panel a box in a window's middle stands in.
private final class Card: NSView {
    init(_ content: NSView) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 12
        layer?.borderWidth = 1
        layer?.borderColor = NSColor.separatorColor.cgColor
        layer?.masksToBounds = true
        content.autoresizingMask = [.width, .height]
        addSubview(content)
    }

    required init?(coder: NSCoder) { nil }

    /// Its own, so none reaches what is under it.
    override func mouseDown(with event: NSEvent) {}
    override func rightMouseDown(with event: NSEvent) {}
}
