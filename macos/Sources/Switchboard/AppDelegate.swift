import AppKit
import SwitchboardKit

/// The app: one window attached to the workspace's server, which it starts
/// when none runs, or saying why it isn't. Closing the window quits the app
/// and leaves the server running.
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1232, height: 826),
        styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
        backing: .buffered, defer: false)
    private let workspace = WorkspaceView()
    private lazy var status = StatusView { [weak self] in self?.act($0) }
    private var connection: Connection?
    private var server: Server?
    /// Whether the server was upgraded for the attach under way.
    private var wasUpgraded = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.mainMenu = mainMenu()
        window.title = "Switchboard"
        window.titlebarAppearsTransparent = true
        window.appearance = NSAppearance(named: .darkAqua)
        window.minSize = NSSize(width: 480, height: 240)
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        window.setFrameAutosaveName("workspace")
        workspace.send = { [weak self] in self?.connection?.send($0) }
        workspace.openLink = { [weak self] in self?.server?.open($0, from: $1) }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        attach()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func windowDidBecomeKey(_ notification: Notification) { workspace.focusChanged() }
    func windowDidResignKey(_ notification: Notification) { workspace.focusChanged() }

    private func show(_ said: Status) {
        connection = nil
        status.show(said)
        window.title = "Switchboard"
        window.contentView = status
    }

    private func act(_ remedy: Status.Remedy) {
        switch remedy {
        case .tryAgain, .open:
            wasUpgraded = false
            attach()
        case .upgrade: upgrade()
        }
    }

    private func attach() {
        show(.looking)
        DispatchQueue.global(qos: .userInitiated).async {
            let own = ProcessInfo.processInfo.environment
            let home = own["HOME"].map { URL(filePath: $0) }
                ?? FileManager.default.homeDirectoryForCurrentUser
            let found = Status.findServer(home: home, own: own)
            DispatchQueue.main.async {
                switch found {
                case .success(let server): self.attach(to: server, home: home)
                case .failure(let why): self.show(why.status)
                }
            }
        }
    }

    private func attach(to server: Server, home: URL) {
        self.server = server
        workspace.clear()
        connection = Connection(
            to: server, size: workspace.grid(in: window), home: home,
            receive: { [weak self] in self?.receive($0) },
            end: { [weak self] in self?.end($0) })
        if connection == nil { end(.gone) }
    }

    /// The workspace takes the window with its first screen, so nothing is
    /// drawn for a server that turns out to speak another version.
    private func receive(_ message: FromServer) {
        guard case .screen = message, window.contentView !== workspace else {
            return workspace.take(message)
        }
        wasUpgraded = false
        // In the window first, whose title and appearance the screen sets.
        window.contentView = workspace
        workspace.take(message)
        window.makeFirstResponder(workspace)
        workspace.focusChanged()
    }

    private func end(_ why: Connection.End) {
        show(.after(why, wasUpgraded: wasUpgraded))
    }

    private func upgrade() {
        guard let server else { return attach() }
        show(.upgrading)
        DispatchQueue.global(qos: .userInitiated).async {
            let failure = server.upgrade()
            DispatchQueue.main.async {
                if let failure { return self.show(.notUpgraded(failure)) }
                self.wasUpgraded = true
                self.attach()
            }
        }
    }

    private func mainMenu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(
            submenu("Switchboard", [
                item("About Switchboard", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
                .separator(),
                item("Hide Switchboard", #selector(NSApplication.hide(_:)), "h"),
                .separator(),
                item("Quit Switchboard", #selector(NSApplication.terminate(_:)), "q"),
            ]))
        menu.addItem(
            submenu("Edit", [
                item("Copy", #selector(NSText.copy(_:)), "c"),
                item("Paste", #selector(NSText.paste(_:)), "v"),
            ]))
        menu.addItem(
            submenu("View", [
                item("Font…", #selector(WorkspaceView.pickFont)),
                item("Larger Text", #selector(WorkspaceView.makeTextLarger), "+"),
                sameWithoutShift(#selector(WorkspaceView.makeTextLarger), "="),
                item("Smaller Text", #selector(WorkspaceView.makeTextSmaller), "-"),
                item("Usual Size", #selector(WorkspaceView.makeTextUsualSize), "0"),
            ]))
        menu.addItem(
            submenu("Window", [
                item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
                item("Close", #selector(NSWindow.performClose(_:)), "w"),
            ]))
        return menu
    }

    private func item(_ title: String, _ action: Selector, _ key: String = "") -> NSMenuItem {
        NSMenuItem(title: title, action: action, keyEquivalent: key)
    }

    /// The key an item has, for a layout that types it only with Shift.
    private func sameWithoutShift(_ action: Selector, _ key: String) -> NSMenuItem {
        let item = item("", action, key)
        item.isHidden = true
        item.allowsKeyEquivalentWhenHidden = true
        return item
    }

    private func submenu(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
        let item = NSMenuItem()
        item.submenu = NSMenu(title: title)
        item.submenu?.items = items
        return item
    }
}
