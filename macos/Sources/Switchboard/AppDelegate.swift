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
    private let menuBar = MenuBar()
    private lazy var status = StatusView { [weak self] in self?.act($0) }
    private let notifications = Notifications()
    private lazy var waiting = WaitingMenu { [weak self] in self?.open(tab: $0) }
    /// Whether macOS lets the app show notifications, once it has said.
    private var mayNotify: Bool?
    /// What was chosen on notifications, until the server can take it: the
    /// choice may have opened the app, or the server may not take this
    /// one's version. It refuses an answer whose prompt has changed.
    private var unsent: [ToServer] = []
    private var connection: Connection?
    private var server: Server?
    /// Whether the server was upgraded for the attach under way.
    private var wasUpgraded = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        // A letter held repeats, as in a terminal, rather than offering its
        // accents.
        UserDefaults.standard.register(defaults: ["ApplePressAndHoldEnabled": false])
        NSApp.mainMenu = menuBar.menu
        NSApp.helpMenu = menuBar.helpMenu
        menuBar.run = { [weak self] in self?.connection?.send(.run($0)) }
        menuBar.opening = { [weak self] in self?.connection?.send(.commands) }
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
        notifications.allowed = { [weak self] in self?.tell(mayNotify: $0) }
        notifications.choose = { [weak self] in self?.choose($1, on: $0) }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        notifications.askLeave()
        attach()
    }

    func applicationDidBecomeActive(_ notification: Notification) { notifications.look() }

    private func tell(mayNotify may: Bool) {
        if mayNotify != may { connection?.send(.notices(may)) }
        mayNotify = may
        sendUnsent()
    }

    /// Sends what was chosen once the workspace is shown, so the server has
    /// taken the app, and knows whether it can say one was refused.
    private func sendUnsent() {
        guard let connection, window.contentView === workspace, mayNotify != nil else { return }
        unsent.forEach(connection.send)
        unsent = []
    }

    private func choose(_ choice: Notice.Choice, on notice: Notice) {
        // Attached to nothing, the window says why it has to wait.
        if choice == .click || connection == nil { bringForward() }
        guard let message = notice.message(for: choice) else { return }
        unsent.append(message)
        sendUnsent()
    }

    private func open(tab: Int) {
        bringForward()
        connection?.send(.open(tab: tab))
    }

    private func bringForward() {
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    private func take(_ now: Waiting) {
        waiting.show(now)
        notifications.keep(now)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) { notifications.letGo() }

    func windowDidBecomeKey(_ notification: Notification) { workspace.focusChanged() }
    func windowDidResignKey(_ notification: Notification) { workspace.focusChanged() }

    private func show(_ said: Status) {
        connection = nil
        menuBar.show([])
        take(.off)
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
        guard let connection else { return end(.gone) }
        if let mayNotify { connection.send(.notices(mayNotify)) }
    }

    /// The workspace takes the window with its first screen, so nothing is
    /// drawn for a server that turns out to speak another version.
    private func receive(_ message: FromServer) {
        if case .commands(let commands) = message { return menuBar.show(commands) }
        switch message {
        case .notice(let notice): return notifications.show(notice)
        case .waiting(let now): return take(now)
        default: break
        }
        guard case .screen = message, window.contentView !== workspace else {
            return workspace.take(message)
        }
        wasUpgraded = false
        // In the window first, whose title and appearance the screen sets.
        window.contentView = workspace
        workspace.take(message)
        window.makeFirstResponder(workspace)
        workspace.focusChanged()
        sendUnsent()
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
}
