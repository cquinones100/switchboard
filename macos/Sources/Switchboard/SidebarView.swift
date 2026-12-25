import SwiftUI
import SwitchboardKit

extension Core.Badge {
    /// The one mark of what a tab's badge stands for: a symbol of the
    /// system's, and its words.
    var mark: (symbol: String, words: String) {
        switch self {
        case .waiting: ("exclamationmark.circle", "Waiting on you")
        case .done: ("checkmark.circle", "Finished")
        case .working: ("circle.dotted", "Working")
        case .background: ("circle.dashed", "Working in the background")
        case .review: ("arrow.triangle.2.circlepath.circle", "In a review loop")
        case .ci: ("gearshape", "Watching its checks")
        case .queue: ("tray.and.arrow.down", "Queue-and-clean")
        case .deploy: ("shippingbox", "Testing the deploy")
        case .scheduled: ("repeat", "A loop between its rounds")
        case .monitor: ("eye", "Monitoring")
        case .idle: ("circle", "Idle")
        case .queued: ("list.number", "In the merge queue")
        case .merged: ("arrow.triangle.merge", "Merged")
        case .landing: ("arrow.down.circle", "Landing")
        case .failing: ("xmark.circle", "Its build fails")
        case .flagged: ("flag", "Flagged")
        case .later: ("clock", "A reminder to come")
        case .reminder: ("bell.badge", "Its reminder is due")
        case .slot: ("hourglass", "Waiting for a build slot")
        }
    }

    func color(in look: Look) -> Color {
        switch self {
        case .waiting, .reminder, .flagged: .orange
        case .done: .green
        case .queue, .queued, .merged, .landing: .purple
        case .failing: .red
        case .working, .background, .review, .ci, .deploy, .scheduled, .monitor, .idle, .later, .slot: look.quiet
        }
    }
}

/// A tab's number filled with the tab's color (board 271), which reads over
/// any row.
private struct NumberPill: View {
    let number: String
    let color: Core.TabColor
    let isLit: Bool

    var body: some View {
        Text(number).font(.system(size: 11, weight: .semibold))
            .foregroundStyle(color.takesDarkWords ? .black.opacity(0.86) : .white)
            .padding(.horizontal, 6).frame(minWidth: 30).frame(height: 18)
            .background(Color(color.rgb), in: Capsule())
            .overlay {
                if isLit {
                    Capsule().inset(by: -1.5).strokeBorder(.white.opacity(0.85), lineWidth: 1.5)
                } else {
                    Capsule().strokeBorder(.black.opacity(0.28), lineWidth: 0.5)
                }
            }
            .fixedSize()
    }
}

/// The sidebar at the window's left (boards 242 to 245, and 271 for the tabs'
/// colors): the session's tabs in
/// their groups, each with its state and the key that goes to it, the panes of
/// the one in front, the notifications, which stay in view as the tabs scroll,
/// and the buttons over and under them.
struct SidebarView: View {
    enum Act {
        case does(Sidebar.Does)
        /// A right click on a tab.
        case menu(Core.TabId)
        case fold(String)
        case find
        /// Clears the filter to a repository.
        case everyRepository
        /// Opens mission control's Reminders.
        case reminders
        /// Runs a command of the server's, by its name.
        case run(String)
    }

    /// The keys the buttons show: the tabs' always, Find's while the
    /// sidebar has the keys too, and the others while `M-` is held.
    struct Keys {
        /// Of each tab, by its number.
        let tabs: [Int: String]
        let find: String
        let notifications: String
        let repository: String
        let newTab: String
        let mission: String
    }

    @Environment(\.look) private var look
    let sidebar: Sidebar
    /// Whether its window has the keys: a menu over it, or another window,
    /// leaves the row lit grey.
    let isWindowKey: Bool
    let front: Core.TabId?
    /// The panes of the tab in front, by what they run, and those on screen.
    let panes: [Core.PaneId: String]
    let shown: [Core.PaneId]
    /// None with the notifications off, and so no bell.
    let unread: Int?
    let keys: Keys
    let stopped: [String]
    /// Where the row lit was last drawn, which its menu goes beside.
    let lit: Caret
    /// Where the restart's row was.
    let restartRow: Caret
    let act: (Act) -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 14) {
                WindowDrag()
                HealthLight(stopped: stopped) { act(.run("health")) }
                if let unread { bell(unread) }
                icon("plus", "New tab") { act(.run("new-claude-tab")) }
                    .overlay(alignment: .bottom) { KeyChip(key: keys.newTab).offset(y: 14) }
            }
            .padding(.trailing, 14).frame(height: TabHeader.firstRowMiddle * 2)
            find
            if let name = sidebar.repositoryName { repository(name) }
            if let restart = sidebar.restart {
                let isChosen = sidebar.chosen == .restart
                RestartRow(restart: restart, isChosen: isChosen, isLit: isChosen && isWindowKey, place: restartRow) {
                    act(.does(sidebar.go(.restart)))
                }
            }
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(spacing: 0) {
                        if sidebar.leftOut > 0 { reminders }
                        ForEach(sidebar.sections) { section in
                            heading(section).id(Sidebar.Row.group(section.id))
                            if !section.isFolded { ForEach(section.tabs) { rows($0, in: section) } }
                        }
                        if sidebar.filter != nil, sidebar.sections.isEmpty {
                            Text("Nothing matches").font(.system(size: 12)).foregroundStyle(look.quiet)
                                .padding(.top, 14)
                        }
                    }
                    .padding(.horizontal, 10).padding(.bottom, 10)
                }
                .onChange(of: sidebar.chosen) { sidebar.chosen.map { scroll.scrollTo($0) } }
                .onChange(of: front) { front.map { scroll.scrollTo(Sidebar.Row.tab($0)) } }
            }
            if !sidebar.notices.isEmpty { notices }
            Divider()
            Button { act(.run("mission-control")) } label: {
                Text("Mission Control").font(.system(size: 11)).foregroundStyle(look.quiet)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).frame(height: 38)
            }
            .buttonStyle(Bare()).focusable(false).lit()
            .overlay(alignment: .trailing) { KeyChip(key: keys.mission).padding(.trailing, 14) }
        }
        .background(look.side)
    }

    private func bell(_ unread: Int) -> some View {
        Button { act(.run("notifications")) } label: {
            HStack(spacing: 4) {
                Image(systemName: "bell").font(.system(size: 13)).foregroundStyle(look.quiet)
                if unread > 0 {
                    Text("\(unread)").font(.system(size: 11, weight: .medium)).foregroundStyle(.orange)
                }
            }
            .frame(minWidth: 22).frame(height: 22)
        }
        .buttonStyle(Bare()).focusable(false).lit().fixedSize().help("Notifications")
        .accessibilityLabel(unread > 0 ? "Notifications, \(unread) unread" : "Notifications")
        .overlay(alignment: .bottom) { KeyChip(key: keys.notifications).offset(y: 14) }
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).font(.system(size: 13)).foregroundStyle(look.quiet)
                .frame(width: 22, height: 22)
        }
        .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }

    private var find: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass").font(.system(size: 11)).foregroundStyle(look.quiet)
            TypedText(typed: sidebar.filter?.typed, placeholder: "Find a tab")
            if sidebar.filter == nil, !keys.find.isEmpty { KeyChip(key: keys.find) }
        }
        .font(.system(size: 12)).padding(.horizontal, 9).frame(height: 28)
        .background(look.lit.opacity(0.6), in: RoundedRectangle(cornerRadius: 7))
        .overlay {
            if sidebar.filter != nil { RoundedRectangle(cornerRadius: 7).strokeBorder(look.ring, lineWidth: 2) }
        }
        .contentShape(Rectangle()).onTapGesture { act(.find) }.pointed(.iBeam)
        .padding(.horizontal, 14).padding(.bottom, 6)
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isButton)
    }

    private func repository(_ name: String) -> some View {
        Button { act(.everyRepository) } label: {
            HStack(spacing: 7) {
                Text(name).font(.system(size: 12, weight: .medium)).foregroundStyle(look.text).truncationMode(.middle)
                Text("\(sidebar.share.its) of \(sidebar.share.all)").font(.system(size: 11)).foregroundStyle(look.quiet)
                    .layoutPriority(1)
                Spacer(minLength: 0)
                KeyChip(key: keys.repository)
                Image(systemName: "xmark").font(.system(size: 9, weight: .semibold)).foregroundStyle(look.quiet)
            }
            .lineLimit(1).padding(.horizontal, 9).frame(height: 26)
            .background(look.lit, in: RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(Bare()).focusable(false).lit().help("Show every repository's tabs")
        .padding(.horizontal, 14).padding(.bottom, 6)
        .accessibilityLabel("Filtered to \(name), \(sidebar.share.its) of \(sidebar.share.all) tabs")
    }

    private var reminders: some View {
        let words = sidebar.leftOut == 1 ? "1 reminder" : "\(sidebar.leftOut) reminders"
        return HStack {
            Button { act(.reminders) } label: {
                HStack(spacing: 5) {
                    Image(systemName: Core.Badge.later.mark.symbol).font(.system(size: 11))
                    Text("\(sidebar.leftOut)").font(.system(size: 11, weight: .medium))
                }
                .foregroundStyle(look.quiet).padding(.horizontal, 9).frame(height: 22)
                .background(look.lit.opacity(0.6), in: Capsule())
            }
            .buttonStyle(Bare()).focusable(false).lit().help("\(words) to come, left out of the sidebar")
            .accessibilityLabel("\(words) to come")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 4).padding(.top, 6)
    }

    private func heading(_ section: Sidebar.Section) -> some View {
        let isChosen = sidebar.chosen == .group(section.id), isLit = isChosen && isWindowKey
        let quiet = isLit ? .white : look.quiet
        let names = section.isFolded ? section.repositories.joined(separator: " · ") : ""
        return Button { act(.fold(section.id)) } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 6) {
                    Text(section.group.name).font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(isLit ? .white : section.needsYou ? .orange : look.quiet)
                    Image(systemName: section.isFolded ? "chevron.right" : "chevron.down")
                        .font(.system(size: 8, weight: .semibold)).foregroundStyle(quiet)
                    Spacer(minLength: 0)
                    // Folded, one waiting on you still shows.
                    if section.isFolded {
                        HStack(spacing: 4) {
                            ForEach(section.tabs.prefix(8)) { tab in mark(tab, isLit: isLit).font(.system(size: 10)) }
                        }
                    }
                    Text("\(section.tabs.count)").font(.system(size: 11)).foregroundStyle(quiet)
                }
                .frame(height: 26)
                if !names.isEmpty {
                    Text(names).font(.system(size: 11)).foregroundStyle(quiet).padding(.bottom, 6)
                }
            }
            .lineLimit(1).padding(.horizontal, 10)
            .background(isLit ? look.ring : isChosen ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(Bare()).focusable(false).lit()
        // While finding, every group stays unfolded.
        .pointed(sidebar.filter == nil ? .pointingHand : .arrow).padding(.top, 6)
        .accessibilityLabel("\(section.group.name), \(section.tabs.count)\(names.isEmpty ? "" : ", \(names)")")
        .accessibilityValue(section.isFolded ? "Folded" : "Unfolded")
    }

    private var notices: some View {
        VStack(spacing: 0) {
            Divider()
            HStack {
                Text("Notifications").font(.system(size: 11, weight: .semibold))
                Spacer(minLength: 0)
                Text("\(sidebar.notices.map(\.count).reduce(0, +))").font(.system(size: 11))
            }
            .foregroundStyle(look.quiet).padding(.horizontal, 10).frame(height: 26).padding(.top, 6)
            ForEach(sidebar.notices) { row($0) }
        }
        .padding(.horizontal, 10).padding(.bottom, 8)
    }

    private func row(_ line: Core.Parts.NoticeLine) -> some View {
        let isChosen = sidebar.chosen == .notices(line.id), isLit = isChosen && isWindowKey
        let quiet = isLit ? .white.opacity(0.8) : look.quiet
        return Button { act(.does(sidebar.go(.notices(line.id)))) } label: {
            HStack(spacing: 6) {
                Text(line.title).font(.system(size: 12, weight: .medium))
                    .foregroundStyle(isLit ? .white : look.text).layoutPriority(1)
                Text("\(line.count)").font(.system(size: 11)).foregroundStyle(isLit ? .white : .orange).layoutPriority(1)
                Text(line.words).font(.system(size: 11)).foregroundStyle(quiet)
                Spacer(minLength: 0)
            }
            .lineLimit(1).padding(.horizontal, 10).frame(height: 26)
            .background(isLit ? look.ring : isChosen ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(Bare()).focusable(false).lit().help(line.words)
        .accessibilityLabel("\(line.title), \(line.count), \(line.words)")
    }

    @ViewBuilder private func rows(_ tab: Core.Tab, in section: Sidebar.Section) -> some View {
        row(tab, from: section.namesRepository ? tab.repository : nil).id(Sidebar.Row.tab(tab.id))
        ForEach(sidebar.panes(of: tab), id: \.self) { row($0, of: tab.id).id(Sidebar.Row.pane($0, of: tab.id)) }
    }

    private func row(_ tab: Core.Tab, from repository: String?) -> some View {
        let isChosen = sidebar.chosen == .tab(tab.id), isLit = isChosen && isWindowKey
        let quiet = isLit ? .white.opacity(0.8) : look.quiet
        return Button { act(.does(sidebar.go(.tab(tab.id)))) } label: {
            HStack(spacing: 10) {
                mark(tab, isLit: isLit).frame(width: 16)
                VStack(alignment: .leading, spacing: 2) {
                    Text(tab.name).font(.system(size: 13, weight: .medium))
                        .foregroundStyle(isLit ? .white : look.text)
                    let its = tab.says.isEmpty ? tab.waitsOn ?? tab.branch ?? "" : tab.says
                    let under = [repository ?? "", its].filter { !$0.isEmpty }.joined(separator: " · ")
                    if !under.isEmpty { Text(under).font(.system(size: 11)).foregroundStyle(quiet) }
                }
                Spacer(minLength: 0)
                let number = keys.tabs[tab.number] ?? "\(tab.number)"
                if let color = tab.color {
                    NumberPill(number: number, color: color, isLit: isLit)
                } else {
                    Text(number).font(.system(size: 11)).foregroundStyle(quiet)
                }
            }
            .lineLimit(1).padding(.horizontal, 10).frame(height: 44)
            .background(
                isLit ? look.ring : isChosen || tab.id == front ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 7))
            .background { if isChosen { place } }
        }
        .buttonStyle(Bare()).focusable(false).lit()
        .onRightClick { act(.menu(tab.id)) }
        .accessibilityLabel("Tab \(tab.number), \(tab.name), \(tab.badge.mark.words)")
        .accessibilityAddTraits(tab.id == front ? .isSelected : [])
    }

    private var place: some View {
        GeometryReader { room in
            let at = room.frame(in: .global)
            Color.clear.onChange(of: at, initial: true) { lit.rect = at }
        }
    }

    private func row(_ pane: Core.PaneId, of tab: Core.TabId) -> some View {
        let isShown = shown.contains(pane)
        let isChosen = sidebar.chosen == .pane(pane, of: tab), isLit = isChosen && isWindowKey
        return HStack(spacing: 8) {
            Button { act(.does(sidebar.go(.pane(pane, of: tab)))) } label: {
                HStack(spacing: 8) {
                    Image(systemName: isShown ? "rectangle.fill" : "rectangle").font(.system(size: 9))
                    Text(panes[pane] ?? "").font(.system(size: 12))
                    Spacer(minLength: 0)
                }
                .foregroundStyle(isLit ? .white : isShown ? look.text : look.quiet)
            }
            .buttonStyle(Bare()).focusable(false)
            .help(isShown ? "On the screen" : "Put it on the screen")
            if isShown, shown.count > 1 {
                icon("minus", "Take off the screen, left running") { act(.does(.takeOff(pane))) }
            }
        }
        .lineLimit(1).padding(.leading, 36).padding(.trailing, 6).frame(height: 24)
        .background(isLit ? look.ring : isChosen ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 7))
        .background { if isChosen { place } }
    }

    private func mark(_ tab: Core.Tab, isLit: Bool) -> some View {
        Image(systemName: tab.badge.mark.symbol).foregroundStyle(isLit ? .white : tab.badge.color(in: look))
            .help(tab.badge.mark.words)
    }
}
