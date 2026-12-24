import SwiftUI
import SwitchboardKit

/// The tabs at the window's left (board 242), each with what its Claude is
/// doing and the key that goes to it, and the panes of the one in front.
struct TabListView: View {
    @Environment(\.look) private var look
    let list: TabList
    let tabs: [Core.Tab]
    let front: Core.TabId?
    /// The panes of the tab in front, by what they run, and those on screen.
    let panes: [Core.PaneId: String]
    let shown: [Core.PaneId]
    /// The key of each tab, by its number.
    let keys: [Int: String]
    /// While `M-` is held.
    let notificationsKey: String
    let newTabKey: String
    let missionKey: String
    let stopped: [String]
    let openHealth: () -> Void
    let does: (TabList.Does) -> Void
    let openNotifications: () -> Void
    let newTab: () -> Void
    let openMission: () -> Void
    let menu: (Core.TabId) -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 14) {
                WindowDrag()
                HealthLight(stopped: stopped, open: openHealth)
                icon("bell", "Notifications", openNotifications).overlay(alignment: .bottom) {
                    KeyChip(key: notificationsKey).offset(y: 14)
                }
                icon("plus", "New tab", newTab).overlay(alignment: .bottom) {
                    KeyChip(key: newTabKey).offset(y: 14)
                }
            }
            .padding(.trailing, 14).frame(height: TabHeader.height)
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(tabs) { tab in
                            row(tab).id(TabList.Row.tab(tab.id))
                            ForEach(tab.id == front && tab.panes.count > 1 ? tab.panes : [], id: \.self) {
                                row($0, of: tab.id).id(TabList.Row.pane($0, of: tab.id))
                            }
                        }
                    }
                    .padding(.horizontal, 10).padding(.bottom, 10)
                }
                .onChange(of: list.chosen) { scroll.scrollTo(list.chosen) }
                .onChange(of: front) { scroll.scrollTo(front.map(TabList.Row.tab)) }
            }
            Divider()
            Button(action: openMission) {
                Text("Mission Control").font(.system(size: 11)).foregroundStyle(look.quiet)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).frame(height: 38)
            }
            .buttonStyle(Bare()).focusable(false).lit()
            .overlay(alignment: .trailing) { KeyChip(key: missionKey).padding(.trailing, 14) }
        }
        .background(look.side)
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).font(.system(size: 13)).foregroundStyle(look.quiet)
                .frame(width: 22, height: 22)
        }
        .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }

    private func row(_ tab: Core.Tab) -> some View {
        Button { does(TabList.go(.tab(tab.id))) } label: {
            HStack(spacing: 10) {
                mark(tab).frame(width: 16)
                VStack(alignment: .leading, spacing: 2) {
                    Text(tab.name).font(.system(size: 13, weight: .medium)).foregroundStyle(look.text)
                    let under = tab.says.isEmpty ? tab.branch ?? "" : tab.says
                    if !under.isEmpty { Text(under).font(.system(size: 11)).foregroundStyle(look.quiet) }
                }
                Spacer(minLength: 0)
                Text(keys[tab.number] ?? "").font(.system(size: 11)).foregroundStyle(look.quiet)
            }
            .lineLimit(1).padding(.horizontal, 10).frame(height: 44)
            .background(tab.id == front ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 7))
            .overlay { ring(.tab(tab.id)) }
        }
        .buttonStyle(Bare()).focusable(false).lit()
        .onRightClick { menu(tab.id) }
        .accessibilityLabel("Tab \(tab.number), \(tab.name)")
    }

    private func row(_ pane: Core.PaneId, of tab: Core.TabId) -> some View {
        let isShown = shown.contains(pane)
        return HStack(spacing: 8) {
            Button { does(TabList.go(.pane(pane, of: tab))) } label: {
                HStack(spacing: 8) {
                    Image(systemName: isShown ? "rectangle.fill" : "rectangle").font(.system(size: 9))
                    Text(panes[pane] ?? "").font(.system(size: 12))
                    Spacer(minLength: 0)
                }
                .foregroundStyle(isShown ? look.text : look.quiet)
            }
            .buttonStyle(Bare()).focusable(false)
            .help(isShown ? "On the screen" : "Put it on the screen")
            if isShown, shown.count > 1 {
                icon("minus", "Take off the screen, left running") { does(.takeOff(pane)) }
            }
        }
        .lineLimit(1).padding(.leading, 36).padding(.trailing, 6).frame(height: 24)
        .overlay { ring(.pane(pane, of: tab)) }
    }

    /// Around the row chosen while the list has the keys.
    @ViewBuilder private func ring(_ row: TabList.Row) -> some View {
        if list.chosen == row {
            RoundedRectangle(cornerRadius: 7).strokeBorder(look.ring, lineWidth: 2)
        }
    }

    @ViewBuilder private func mark(_ tab: Core.Tab) -> some View {
        switch tab.claude {
        case .waiting: Image(systemName: "exclamationmark.circle").foregroundStyle(.orange)
        case .done: Image(systemName: "checkmark.circle").foregroundStyle(.green)
        case .working, .background: Image(systemName: "circle.dotted").foregroundStyle(look.quiet)
        case .idle: Image(systemName: "circle").font(.system(size: 9)).foregroundStyle(look.quiet)
        }
    }
}

/// An empty part of the window's top, which a title bar's drag and
/// double-click work on.
struct WindowDrag: NSViewRepresentable {
    final class Area: NSView {
        override func mouseDown(with event: NSEvent) {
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
    }

    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) {}
}

/// The tab in front, over its panes (board 242): its name, where its work
/// stands, the views of it, and what can be done to it.
struct TabHeader: View {
    static let height = 52.0

    struct Segment: Identifiable, Equatable {
        let title: String
        /// The server's command that opens it.
        let command: String
        let isLit: Bool
        let isOffered: Bool
        /// While `M-` is held.
        let key: String

        var id: String { command }
    }

    struct Link: Identifiable, Equatable {
        let words: String
        let url: URL?

        var id: String { words }
    }

    @Environment(\.look) private var look
    let name: String
    let place: String
    let links: [Link]
    let segments: [Segment]
    let listKey: String
    let paletteKey: String
    /// The room the window's buttons take, with no list under them.
    let leading: CGFloat
    let stopped: [String]
    let run: (String) -> Void
    let openLink: (URL) -> Void
    let menu: (NSView) -> Void
    let toggleList: () -> Void
    let openPalette: () -> Void

    var body: some View {
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.system(size: 14, weight: .semibold)).foregroundStyle(look.text)
                HStack(spacing: 4) {
                    Text(place).foregroundStyle(look.quiet)
                    ForEach(links) { link in
                        if !(place.isEmpty && link == links.first) { Text("·").foregroundStyle(look.quiet) }
                        if let url = link.url {
                            Button { openLink(url) } label: { Text(link.words).foregroundStyle(look.ring) }
                                .buttonStyle(Bare()).focusable(false).help(url.absoluteString)
                        } else {
                            Text(link.words).foregroundStyle(look.quiet)
                        }
                    }
                }
                .font(.system(size: 11))
            }
            .lineLimit(1).layoutPriority(-1)
            Spacer(minLength: 0)
            HStack(spacing: 2) { ForEach(segments) { segment($0) } }
                .padding(2).background(look.lit.opacity(0.6), in: RoundedRectangle(cornerRadius: 8))
            Spacer(minLength: 0)
            HealthLight(stopped: stopped) { run("health") }
            MenuButton(says: "What to do with this tab", open: menu).frame(width: 22, height: 22)
            icon("sidebar.left", "Show or hide the tabs", toggleList)
                .overlay(alignment: .bottom) { KeyChip(key: listKey).offset(y: 14) }
            icon("command", "Command palette", openPalette)
                .overlay(alignment: .bottom) { KeyChip(key: paletteKey).offset(y: 14) }
        }
        .padding(.leading, 18 + leading).padding(.trailing, 14)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(WindowDrag())
        .overlay(alignment: .bottom) { Rectangle().fill(look.edge).frame(height: 1) }
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).font(.system(size: 13)).foregroundStyle(look.quiet)
                .frame(width: 22, height: 22)
        }
        .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }

    private func segment(_ its: Segment) -> some View {
        Button { run(its.command) } label: {
            Text(its.title).font(.system(size: 12, weight: .medium))
                .foregroundStyle(its.isLit ? look.text : look.quiet)
                .padding(.horizontal, 12).frame(height: 24)
                .background(its.isLit ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(Bare()).focusable(false).lit().disabled(!its.isOffered)
        .opacity(its.isOffered ? 1 : 0.45)
        .overlay(alignment: .bottom) { KeyChip(key: its.key).offset(y: 14) }
    }
}

/// What quietly stopped, by how many: nothing while all is well.
struct HealthLight: View {
    @Environment(\.look) private var look
    let stopped: [String]
    let open: () -> Void

    var body: some View {
        if !stopped.isEmpty {
            Button(action: open) {
                HStack(spacing: 4) {
                    Circle().fill(look.red).frame(width: 8, height: 8)
                    Text("\(stopped.count)").font(.system(size: 11)).foregroundStyle(look.quiet)
                }
                .frame(height: 22)
            }
            .buttonStyle(Bare()).focusable(false).lit().fixedSize()
            .help(stopped.joined(separator: ", "))
            .accessibilityLabel("Stopped: \(stopped.joined(separator: ", "))")
        }
    }
}
