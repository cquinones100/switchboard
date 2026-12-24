import AppKit
import SwitchboardKit

/// The menu bar: the app's own items, and every command of the palette's
/// that the server lists, in the menus `CommandMenus` gives them. It asks
/// for the list again as the bar opens, and changes only what differs, since
/// the answer comes while a menu may be open. Help searches it all.
///
/// A command every Mac app has a key for (`Command.macs`) has that one, its
/// own written after its name. ⌘W closes the tab while the workspace has the
/// keys, mission control while that is over it, and the window in front while
/// another does or no server runs.
final class MenuBar: NSObject {
    let menu = NSMenu()
    /// Runs a command, by its name.
    var run: (String) -> Void = { _ in }
    /// Opens the app's palette.
    var openPalette: () -> Void = {}
    /// Closes what ⌘W closes before the window in front; whether there was
    /// any.
    var closeView: () -> Bool = { false }
    /// The bar is opening.
    var opening: () -> Void = {}

    private let app = MenuBar.submenu("Switchboard", [
        item("About Switchboard", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
        .separator(),
    ])
    private let help = MenuBar.submenu("Help", [])
    private let more = MenuBar.submenu("More", [])
    /// The one macOS puts its search in.
    var helpMenu: NSMenu? { help.submenu }
    /// How many of the app's own items lead the bar: its menu, Edit, View.
    private let leading = 3
    private var commands: [Command] = []
    private var shown = CommandMenus([])
    private var keys: KeyTable?
    /// Whether the workspace has the keys, so ⌘W is its tab's.
    var isWorkspaceInFront = false {
        didSet { if isWorkspaceInFront != oldValue { shareCloseKey() } }
    }
    private let close = MenuBar.item("Close", #selector(chooseClose), "w")
    private let closeWindow = MenuBar.item("Close Window", #selector(NSWindow.performClose(_:)), "w")
    private var closeTab: NSMenuItem?
    private let palette = MenuBar.item("Command Palette…", #selector(choosePalette))
    private var bar: [NSMenuItem] = []

    override init() {
        super.init()
        menu.items = [
            app,
            Self.submenu("Edit", [
                Self.item("Cut", #selector(NSText.cut(_:)), "x"),
                Self.item("Copy", #selector(NSText.copy(_:)), "c"),
                Self.item("Paste", #selector(NSText.paste(_:)), "v"),
            ]),
            Self.submenu("View", [
                palette, .separator(),
                Self.item("Font…", #selector(WorkspaceView.pickFont)),
                Self.item("Larger Text", #selector(WorkspaceView.makeTextLarger), "+"),
                Self.item("Smaller Text", #selector(WorkspaceView.makeTextSmaller), "-"),
                Self.item("Usual Size", #selector(WorkspaceView.makeTextUsualSize), "0"),
            ]),
            Self.submenu("Window", [
                Self.item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
                close, closeWindow,
            ]),
            help,
        ]
        closeWindow.keyEquivalentModifierMask = [.command, .shift]
        (palette.target, close.target) = (self, self)
        palette.allowsAutomaticKeyEquivalentLocalization = false
        let hideOthers = Self.item(
            "Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h")
        hideOthers.keyEquivalentModifierMask = [.command, .option]
        app.submenu?.items += [
            .separator(),
            Self.item("Hide Switchboard", #selector(NSApplication.hide(_:)), "h"), hideOthers,
            .separator(),
            Self.item("Quit Switchboard", #selector(NSApplication.terminate(_:)), "q"),
        ]
        NotificationCenter.default.addObserver(
            self, selector: #selector(barOpened), name: NSMenu.didBeginTrackingNotification,
            object: menu)
    }

    @objc private func barOpened(_ notification: Notification) { opening() }

    /// Shows the commands the server lists, none with no server, by how its
    /// table has the keys pressed.
    func show(_ commands: [Command], keys: KeyTable?) {
        self.commands = commands
        let now = CommandMenus(commands)
        if now == shown, keys == self.keys { return }
        (shown, self.keys) = (now, keys)
        closeTab = nil
        showPaletteKey()
        if let menu = app.submenu { fill(menu, with: now.app, from: 2) }
        if let menu = help.submenu { fill(menu, with: now.help, from: 0) }
        bar = place(now.bar, in: menu, at: leading, over: bar)
        showMore(now.more)
        closeWindow.keyEquivalent = keys?.givesMenus("W") == false ? "" : "w"
        shareCloseKey()
    }

    /// The palette's key, as every command's is shown.
    private func showPaletteKey() {
        let its = keys?.palette
        let (key, modifiers) = its?.key?.equivalent(keys?.meta ?? .option) ?? ("", [])
        let written = its?.key == nil ? its?.written ?? "" : ""
        palette.title = written.isEmpty ? "Command Palette…" : "Command Palette…  \(written)"
        palette.keyEquivalent = key
        palette.keyEquivalentModifierMask = modifiers
    }

    /// The table changed, which may change no command the server lists.
    func show(keys: KeyTable?) { show(commands, keys: keys) }

    /// Gives ⌘W to the tab or to the window in front, never both.
    private func shareCloseKey() {
        let isTabs = isWorkspaceInFront && closeTab != nil
        closeTab?.keyEquivalent = isTabs ? "w" : ""
        close.isHidden = isTabs
    }

    private var moreItems: [NSMenuItem] = []

    private func showMore(_ menus: [CommandMenus.Menu]) {
        guard let inside = more.submenu else { return }
        moreItems = place(menus, in: inside, at: 0, over: moreItems)
        let isIn = more.menu != nil
        if menus.isEmpty, isIn { menu.removeItem(more) }
        if !menus.isEmpty, !isIn { menu.insertItem(more, at: leading + bar.count) }
    }

    /// Puts a submenu for each of `menus` in `parent` from `start` on, those
    /// already there (`old`) kept.
    private func place(
        _ menus: [CommandMenus.Menu], in parent: NSMenu, at start: Int, over old: [NSMenuItem]
    ) -> [NSMenuItem] {
        let titles = Set(menus.map(\.title))
        for item in old where !titles.contains(item.title) { parent.removeItem(item) }
        return menus.enumerated().map { index, group in
            let there = old.first { $0.title == group.title }
            let item = there ?? Self.submenu(group.title, [])
            if there == nil { parent.insertItem(item, at: start + index) }
            if let inside = item.submenu { fill(inside, with: group.commands, from: 0) }
            return item
        }
    }

    /// Makes the commands' items those of a menu from `start` on, each
    /// changed where it is.
    private func fill(_ menu: NSMenu, with commands: [Command], from start: Int) {
        menu.autoenablesItems = menu === app.submenu
        let old = menu.items.dropFirst(start).filter { $0.action == #selector(choose) }
        for item in old.dropFirst(commands.count) { menu.removeItem(item) }
        for (index, command) in commands.enumerated() {
            let item = index < old.count ? old[old.startIndex + index] : NSMenuItem()
            item.target = self
            item.action = #selector(choose)
            item.representedObject = command.name
            item.isEnabled = !command.hidden
            if let mac = Command.macs[command.name], keys?.givesMenus(mac) == true {
                item.title = command.titleWithKey
                item.keyEquivalent = String(Character(mac))
                item.keyEquivalentModifierMask = .command
                if command.name == Command.closeTab { closeTab = item }
            } else {
                let (key, modifiers) = command.key?.equivalent(keys?.meta ?? .option) ?? ("", [])
                item.title = command.title
                item.keyEquivalent = key
                item.keyEquivalentModifierMask = modifiers
            }
            item.allowsAutomaticKeyEquivalentLocalization = false
            if index >= old.count { menu.insertItem(item, at: start + index) }
        }
    }

    @objc private func choose(_ sender: NSMenuItem) {
        if let name = sender.representedObject as? String { run(name) }
    }

    @objc private func choosePalette() { openPalette() }

    @objc private func chooseClose(_ sender: NSMenuItem) {
        if !closeView() { NSApp.sendAction(#selector(NSWindow.performClose(_:)), to: nil, from: sender) }
    }

    private static func item(_ title: String, _ action: Selector, _ key: String = "") -> NSMenuItem {
        NSMenuItem(title: title, action: action, keyEquivalent: key)
    }

    private static func submenu(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        item.submenu = NSMenu(title: title)
        item.submenu?.items = items
        return item
    }
}

extension MenuBar: NSMenuItemValidation {
    /// Asked of the commands in the app's menu, whose other items macOS
    /// enables, of Close, and of the palette, which needs a server.
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item === close { return true }
        if item === palette { return keys != nil }
        return shown.app.first { $0.name == item.representedObject as? String }?.hidden == false
    }
}
