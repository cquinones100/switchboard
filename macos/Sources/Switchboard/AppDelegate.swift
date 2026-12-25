import AppKit
import CoreSpotlight
import QuickLookUI
import SwitchboardKit

/// The app: a window attached to the workspace's server, which it starts
/// when none runs, or saying why it isn't, with mission control over it while
/// that is open (`missionControl`; `mission` is a window of the server's, for
/// M-j's and M-o's pickers). Closing it quits the app and leaves the server running.
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let window = ClickedWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1232, height: 826),
        styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
        backing: .buffered, defer: false)
    private let pictures = Pictures()
    private lazy var workspace = WorkspaceView(pictures: pictures)
    private let menuBar = MenuBar()
    private let pointer = Pointer()
    private lazy var mission = MissionWindow(
        pictures: pictures, typing: workspace.typing,
        painter: { [unowned self] in workspace.painter },
        open: { [weak self] in if WebLink.url($0.absoluteString) != nil { self?.server?.open($0, from: nil) } })
    private lazy var missionControl: MissionControlPresenter = MissionControlPresenter(
        MissionControlPresenter.Outside(
            send: { [weak self] in
                self?.workspace.prepare(for: $0)
                self?.connection?.send($0)
            }, on: { [weak self] in self?.workspace.on }, actions: actions,
            keys: { [unowned self] in workspace.typing.keys() },
            openLink: { [weak self] in if WebLink.url($0.absoluteString) != nil { self?.server?.open($0, from: nil) } },
            changed: { [weak self] in self?.focusChanged() }),
        pictures: pictures, over: workspace)
    /// What goes over the core protocol.
    private lazy var actions: Actions = Actions(
        Actions.Outside(
            send: { [weak self] in self?.send($0) },
            openLink: { [weak self] in if WebLink.url($0.absoluteString) != nil { self?.server?.open($0, from: nil) } },
            show: { [weak self] in self?.preview($0) },
            window: { [unowned self] in overWindow },
            welcomed: { [weak self] in self?.welcomed() },
            read: { [weak self] in self?.workspace.work.changed($0) },
            end: { [weak self] in self?.end($0) },
            leaveMission: { [weak self] in self?.missionControl.leave() },
            partsChanged: { [weak self] in self?.missionControl.hold($0) },
            changed: { [weak self] in
                self?.workspace.client = $0
                self?.workspace.changed()
            },
            drew: { [weak self] in self?.workspace.drew($0, $1) },
            go: { [weak self] in self?.workspace.go(to: $0, $1) }))
    /// When a command was last run.
    private var lastRun = Date.distantPast
    /// The boxes up, and mission control, as last said.
    private var boxes: Boxes?
    private var shownMission: Mission?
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
    private let quickLook = QuickLook()
    private let spotlight = Spotlight()
    /// Chosen in Spotlight before the workspace showed.
    private var chosen: Spotlight.Chosen?
    /// How often the server was upgraded for the attach under way: once on
    /// the installed binary, and again when that wasn't enough: by itself for
    /// an app built from a clone, and at the button for a release's, which
    /// then replaces a binary of its own version.
    private var upgrades = 0
    private let build = AppBuild(info: Bundle.main.infoDictionary ?? [:])
    /// Whether the installed app was updated for it.
    private var wasAppUpdated = false
    private var ending: DispatchSourceSignal?

    func applicationDidFinishLaunching(_ notification: Notification) {
        // A letter held repeats, as in a terminal, rather than offering its
        // accents.
        UserDefaults.standard.register(defaults: ["ApplePressAndHoldEnabled": false])
        NSApp.mainMenu = menuBar.menu
        NSApp.helpMenu = menuBar.helpMenu
        menuBar.run = { [weak self] in self?.send(.run($0, on: self?.workspace.on)) }
        menuBar.openPalette = { [weak self] in self?.actions.openPalette() }
        mission.resized = { [weak self] in self?.actions.layOut() }
        mission.tookKeys = { [weak self] in self?.missionControl.close() }
        mission.closing = { [weak self] in self?.actions.leave($0) }
        menuBar.closeView = { [weak self] in
            guard let self, window.isKeyWindow, missionControl.isOpen else { return false }
            missionControl.close()
            return true
        }
        menuBar.opening = { [weak self] in self?.connection?.send(.commands) }
        window.title = "Switchboard"
        window.titlebarAppearsTransparent = true
        window.appearance = NSAppearance(named: .darkAqua)
        window.titleVisibility = .hidden
        window.minSize = NSSize(width: 720, height: 360)
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        window.setFrameAutosaveName("workspace")
        workspace.outside = WorkspaceView.Outside(
            send: { [weak self] in self?.connection?.send($0) },
            openLink: { [weak self] in self?.server?.open($0, from: $1) },
            drop: { [weak self] in self?.type($0, into: $1) },
            openPalette: { [weak self] in self?.actions.openPalette() },
            openMenu: { [weak self] in self?.actions.openTabMenu(under: $0) },
            openTabMenu: { [weak self] in self?.actions.tabMenu.open(of: $0, toGo: $1, at: $2) },
            openNotifications: { [weak self] in
                self?.missionControl.goTo(Viewing(view: "notifications", item: $0))
            },
            openReminders: { [weak self] in self?.missionControl.goTo(Viewing(view: MissionControl.reminders, item: nil)) },
            openRepositories: { [weak self] in self?.actions.tabMenu.open($0, pick: $1) },
            filtered: { [weak self] in self?.missionControl.filterChanged() },
            say: { [weak self] in self?.actions.say($0, isWrong: false) },
            looks: { [weak self] in self?.actions.inFront = $0 },
            told: { [weak self] in
                self?.sendUnsent()
                self?.openChosen()
            })
        notifications.allowed = { [weak self] in self?.tell(mayNotify: $0) }
        notifications.choose = { [weak self] in self?.choose($1, on: $0) }
        workspace.work.whole = { [weak self] in self?.actions.whole($0, $1) }
        workspace.work.readAgain = { [weak self] in self?.actions.readAgain($0) }
        watchKeys()
        pointer.start()
        watchEnding()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        notifications.askLeave()
        attach()
    }

    func applicationDidBecomeActive(_ notification: Notification) { notifications.look() }

    /// An update ends the app with a signal, to open the new one
    /// (src/update/app.rs): it goes at once, whatever sheet is up. Handled
    /// rather than ignored, which the programs it runs would inherit.
    private func watchEnding() {
        signal(SIGTERM) { _ in }
        let source = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        source.setEventHandler { [weak self] in
            self?.notifications.letGo()
            exit(0)
        }
        source.resume()
        ending = source
    }

    private func tell(mayNotify may: Bool) {
        if mayNotify != may { connection?.send(.notices(may)) }
        mayNotify = may
        sendUnsent()
    }

    /// Sends what was chosen once the server knows what the workspace has in
    /// front, so it is done there and not in a terminal, and knows whether it can say one was refused.
    private func sendUnsent() {
        guard let connection, workspace.isTold, mayNotify != nil else { return }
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
        unsent.append(.open(tab: tab))
        sendUnsent()
    }

    /// To the workspace, out from under mission control.
    private func bringForward() {
        missionControl.leave()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    private func take(_ now: Waiting) {
        waiting.show(now)
        notifications.keep(now)
    }

    /// An item of the app's chosen in Spotlight.
    func application(
        _ application: NSApplication, continue activity: NSUserActivity,
        restorationHandler: @escaping ([NSUserActivityRestoring]) -> Void
    ) -> Bool {
        guard activity.activityType == CSSearchableItemActionType,
            let identifier = activity.userInfo?[CSSearchableItemActivityIdentifier] as? String,
            let chosen = Spotlight.Chosen(identifier: identifier)
        else { return false }
        self.chosen = chosen
        bringForward()
        openChosen()
        return true
    }

    /// Goes to what was chosen in Spotlight, once the server knows what
    /// the workspace has in front.
    private func openChosen() {
        guard workspace.isTold, let server, let chosen else { return }
        self.chosen = nil
        DispatchQueue.global(qos: .userInitiated).async {
            if !server.open(chosen) { DispatchQueue.main.async { Beep.play() } }
        }
    }

    private func type(_ dropped: Dropped, into pane: Int) {
        guard let server else { return }
        dropped.files(savingIn: server.drops) { files in
            let isTyped = Drops.typed(files).map { server.paste($0, into: pane) } ?? false
            if !isTyped { DispatchQueue.main.async { Beep.play() } }
        }
    }

    override func acceptsPreviewPanelControl(_ panel: QLPreviewPanel!) -> Bool { true }
    override func beginPreviewPanelControl(_ panel: QLPreviewPanel!) { panel.dataSource = quickLook }
    override func endPreviewPanelControl(_ panel: QLPreviewPanel!) { panel.dataSource = nil }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) { notifications.letGo() }

    func windowDidBecomeKey(_ notification: Notification) {
        if window.contentView === workspace { connection?.send(.front(.main)) }
    }

    func windowDidResize(_ notification: Notification) { actions.layOut() }

    /// The window what the app opens itself goes over.
    private var overWindow: NSWindow {
        if window.isKeyWindow { return window }
        guard let mission = mission.shown else { return window }
        return mission.isKeyWindow || boxes?.front == .mission ? mission : window
    }

    func windowWillClose(_ notification: Notification) { NSApp.terminate(nil) }

    /// Any window's keys, a box's among them. Looked at once the one that
    /// takes them has.
    private func watchKeys() {
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
                [weak self] _ in
                DispatchQueue.main.async { self?.focusChanged() }
            }
        }
    }

    private func focusChanged() {
        menuBar.isWorkspaceInFront = window.isKeyWindow && !missionControl.isOpen
        // What is up over a window has its keys.
        var keyed = NSApp.keyWindow
        while let over = keyed?.sheetParent ?? keyed?.parent { keyed = over }
        actions.isWorkspaceInFront = keyed === window && !missionControl.isOpen
        if window.contentView === workspace { workspace.focusChanged() }
    }

    private func show(_ said: Status) {
        connection?.close()
        connection = nil
        menuBar.show([], keys: nil)
        take(.off)
        (boxes, shownMission) = (nil, nil)
        mission.close()
        missionControl.closed()
        // Which may have a last word to say, over the window left.
        actions.stop()
        // A question's sheet would cover the button.
        workspace.clear()
        status.show(said)
        window.title = "Switchboard"
        window.contentView = status
    }

    private func act(_ remedy: Status.Remedy) {
        switch remedy {
        case .tryAgain, .open:
            (upgrades, wasAppUpdated) = (0, false)
            attach()
        case .upgrade:
            // By then you may have installed the app's own commit by hand.
            if upgrades > 1, build?.isRelease == false { upgrades = 0 }
            upgrade()
        case .updateApp: updateApp()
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
        workspace.zooms = SiteZooms(in: server.directory)
        DispatchQueue.global(qos: .utility).async { server.drops.removeOld() }
        connection = Connection(
            to: server, size: workspace.grid(in: window), home: home,
            receive: { [weak self] in self?.receive($0) },
            end: { [weak self] in self?.end($0) })
        guard let connection else { return end(.gone) }
        if let mayNotify { connection.send(.notices(mayNotify)) }
    }

    /// The workspace takes the window once the server has said how it looks,
    /// so nothing is drawn for one that turns out to speak another version.
    private func receive(_ message: FromServer) {
        switch message {
        case .preview(let files):
            return preview(files)
        case .palette: return actions.openPalette()
        case .spotlight(let on):
            if let server { spotlight.set(on: on, server: server) }
            return
        case .tabsChanged: return spotlight.tabsChanged()
        case .commands(let commands):
            actions.commands = commands
            workspace.commands = commands
            return menuBar.show(commands, keys: KeyTable.current)
        case .openView(let viewing): return missionControl.open(viewing)
        case .closeViews: return missionControl.closed()
        case .notice(let notice): return notifications.show(notice)
        case .waiting(let now): return take(now)
        case .mission(let now):
            shownMission = now
            return showMission()
        case .boxes(let now):
            let (before, had) = (boxes?.front ?? .main, Set(boxes?.shown.map(\.id) ?? []))
            boxes = now
            workspace.take(message)
            showMission()
            if now.front != before { bringToFront(now.front) }
            // One a command or an option just run opened beside the panes
            // would be under mission control.
            let asked = max(lastRun, missionControl.lastTaken)
            let isAsked = asked.timeIntervalSinceNow > -2
            if isAsked, now.shown.contains(where: { $0.isAmongPanes && !had.contains($0.id) }) {
                missionControl.close()
            }
            return
        case .keys:
            workspace.take(message)
            menuBar.show(keys: KeyTable.current)
            // What is up shows its keys as they are pressed now.
            if let boxes { workspace.take(.boxes(boxes)) }
            missionControl.keysChanged()
            return showMission()
        case .look where window.contentView !== workspace: break
        case .look:
            workspace.take(message)
            return showMission()
        default: return workspace.take(message)
        }
        // In the window first, whose appearance it sets.
        window.contentView = workspace
        workspace.take(message)
        window.makeFirstResponder(workspace)
        workspace.focusChanged()
        if let server { actions.connect(to: server) }
    }

    /// The server speaks the app's version of both protocols.
    private func welcomed() { (upgrades, wasAppUpdated) = (0, false) }


    private func preview(_ files: [String]) {
        quickLook.show(files.map { URL(filePath: $0) }, over: window)
    }

    private func showMission() {
        mission.show(shownMission, theme: workspace.painter.theme)
        mission.show(boxes)
    }

    private func send(_ message: ToServer) {
        // The menu of what is chosen in mission control is the app's.
        if case .run("context-menu", _) = message, missionControl.isOpen {
            return missionControl.press(Key(.function(10), Mods(shift: true)))
        }
        if case .run = message { lastRun = .now }
        workspace.prepare(for: message)
        connection?.send(message)
    }

    private func bringToFront(_ name: WindowName) {
        switch name {
        case .main: window.makeKeyAndOrderFront(nil)
        case .mission: mission.bringToFront()
        }
    }

    private func end(_ why: Connection.End) {
        let isRelease = build?.isRelease ?? true
        if why.isServerTooOld, upgrades == 1, !isRelease { return upgrade() }
        show(
            .after(
                why, wasUpgraded: upgrades > 0, wasAppUpdated: wasAppUpdated,
                isRelease: isRelease))
    }

    private func upgrade() {
        guard let server else { return attach() }
        show(.upgrading)
        let app = build
        let isStillTooOld = upgrades > 0
        DispatchQueue.global(qos: .userInitiated).async {
            let failure = server.upgrade(to: app, isStillTooOld: isStillTooOld)
            DispatchQueue.main.async {
                if let failure { return self.show(.notUpgraded(failure)) }
                self.upgrades += 1
                self.attach()
            }
        }
    }

    /// Ends this app when it goes through.
    private func updateApp() {
        guard let server else { return attach() }
        show(.updatingApp)
        DispatchQueue.global(qos: .userInitiated).async {
            let failure = server.updateApp()
            DispatchQueue.main.async {
                if let failure { return self.show(.appNotUpdated(failure)) }
                self.wasAppUpdated = true
                self.attach()
            }
        }
    }
}
