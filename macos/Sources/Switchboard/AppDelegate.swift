import AppKit
import SwitchboardKit

/// The app: a window saying whether the server runs, started when it didn't,
/// looked at again each time the app comes to the front. Closing the window
/// quits the app and leaves the server running.
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let window = StatusWindow()
    private var isChecking = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.mainMenu = mainMenu()
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        check()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    private func check() {
        if isChecking { return }
        isChecking = true
        DispatchQueue.global(qos: .userInitiated).async {
            let own = ProcessInfo.processInfo.environment
            let home = own["HOME"].map { URL(filePath: $0) }
                ?? FileManager.default.homeDirectoryForCurrentUser
            let status = Status.check(home: home, own: own)
            DispatchQueue.main.async {
                self.window.show(status)
                self.isChecking = false
            }
        }
    }

    private func mainMenu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(
            submenu("Switchboard", [
                NSMenuItem(
                    title: "About Switchboard",
                    action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
                    keyEquivalent: ""),
                .separator(),
                NSMenuItem(
                    title: "Quit Switchboard", action: #selector(NSApplication.terminate(_:)),
                    keyEquivalent: "q"),
            ]))
        menu.addItem(
            submenu("Edit", [
                NSMenuItem(
                    title: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
            ]))
        menu.addItem(
            submenu("Window", [
                NSMenuItem(
                    title: "Close", action: #selector(NSWindow.performClose(_:)),
                    keyEquivalent: "w")
            ]))
        return menu
    }

    private func submenu(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
        let item = NSMenuItem()
        item.submenu = NSMenu(title: title)
        item.submenu?.items = items
        return item
    }
}
