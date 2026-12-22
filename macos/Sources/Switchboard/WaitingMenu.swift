import AppKit
import SwitchboardKit

/// The tabs waiting on you outside the window: how many you haven't looked
/// at on the Dock's icon, and all of them in the menu bar, each opening its
/// tab.
final class WaitingMenu: NSObject {
    private let open: (Int) -> Void
    private var item: NSStatusItem?

    init(open: @escaping (Int) -> Void) { self.open = open }

    func show(_ waiting: Waiting) {
        NSApp.dockTile.badgeLabel = waiting.badge
        guard waiting.on else {
            item.map(NSStatusBar.system.removeStatusItem)
            item = nil
            return
        }
        let item = item ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.item = item
        item.button?.image = NSImage(
            systemSymbolName: "bubble.left.and.bubble.right",
            accessibilityDescription: "Switchboard: tabs waiting on you")
        item.button?.imagePosition = .imageLeading
        item.button?.title = waiting.count
        item.menu = menu(waiting.tabs)
    }

    private func menu(_ tabs: [Waiting.Tab]) -> NSMenu {
        let menu = NSMenu()
        if tabs.isEmpty {
            // With no action, it is drawn dim and can't be chosen.
            menu.addItem(withTitle: "No tab is waiting on you", action: nil, keyEquivalent: "")
        }
        for tab in tabs {
            let row = NSMenuItem(title: tab.title, action: #selector(choose), keyEquivalent: "")
            row.target = self
            row.tag = tab.tab
            menu.addItem(row)
        }
        return menu
    }

    @objc private func choose(_ row: NSMenuItem) { open(row.tag) }
}
