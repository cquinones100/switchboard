import AppKit
import SwiftUI
import SwitchboardKit

/// Mission control's window, up while the server has mission control open:
/// closing it closes that, and going to it gives it the keys.
final class MissionWindow: NSObject, NSWindowDelegate {
    private let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1280, height: 820),
        styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
        backing: .buffered, defer: true)
    private let model = MissionModel()
    private let typing: Typing
    private let content: KeyView
    private var boxes: BoxPresenter?
    var resized: () -> Void = {}
    /// It has the keys.
    var tookKeys: () -> Void = {}
    /// It is about to go, with whatever is still over it.
    var closing: (NSWindow) -> Void = { _ in }

    init(
        pictures: Pictures, typing: Typing, painter: @escaping () -> CellPainter,
        open: @escaping (URL) -> Void
    ) {
        self.typing = typing
        content = KeyView(typing: typing)
        super.init()
        content.fills()
        let view = MissionView(
            model: model, pictures: pictures, act: { typing.send(.mission($0)) }, open: open)
        content.show(view, look: model.look)
        window.title = "Mission Control"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isMovableByWindowBackground = true
        window.minSize = NSSize(width: 820, height: 420)
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.contentView = content
        window.center()
        window.setFrameAutosaveName("mission")
        boxes = BoxPresenter(
            .mission, over: content, pictures: pictures, typing: typing, painter: painter,
            place: { _ in .zero }, anchor: { [model] in model.chosen })
        content.boxes = boxes
    }

    func show(_ mission: Mission?, theme: Theme) {
        guard let mission else { return close() }
        let look = Look(theme: theme)
        if model.look != look { model.look = look }
        window.appearance = NSAppearance(named: theme.isLight ? .aqua : .darkAqua)
        window.backgroundColor = NSColor(cgColor: theme.background.cgColor)
        if model.mission != mission { model.mission = mission }
        if !window.isVisible, !window.isMiniaturized { window.orderFront(nil) }
    }

    func show(_ now: Boxes?) {
        let isUp = model.mission != nil
        boxes?.show(isUp ? now : nil)
    }

    func close() {
        boxes?.show(nil)
        (model.mission, model.chosen) = (nil, nil)
        if window.isVisible { closing(window) }
        window.orderOut(nil)
    }

    /// The window while mission control is up in it.
    var shown: NSWindow? { model.mission != nil && window.isVisible ? window : nil }

    func bringToFront() {
        guard model.mission != nil else { return }
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(content)
    }

    func windowDidBecomeKey(_ notification: Notification) {
        tookKeys()
        typing.send(.front(.mission))
    }
    func windowDidResize(_ notification: Notification) {
        boxes?.layOut()
        resized()
    }

    /// The server closes it, once told.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        typing.send(.mission(.close))
        return false
    }
}
