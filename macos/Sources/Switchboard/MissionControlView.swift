import SwiftUI
import SwitchboardKit

/// Mission control (boards 249, 250, 254, 255, 256, 258, 259, 265, 266, 268 and 270): the list of views, and the view in
/// front, or several at once. It says what the mouse does; what is chosen and
/// what has the keys are the model's.
struct MissionControlView: View {
    enum Act {
        case show(Core.ViewId)
        case press(row: String, in: Core.ViewId)
        /// The same, opening no menu when it is chosen already.
        case choose(row: String, in: Core.ViewId)
        case rowMenu(row: String, in: Core.ViewId)
        case itemMenu
        /// Of the notification read beside its source's heading.
        case newestMenu(MissionControl.NoticeRow.Newest)
        /// The first of these a routine's menu offers, by what it does.
        case take([String], routine: String)
        case newRoutine
        /// Shows Usage's week, or its today.
        case usage(ofWeek: Bool)
        case sort(ResourceSort.Column)
        /// Opens a tab of the Resources view to its processes, or closes it.
        case fold(Core.ItemId)
        case offer(Core.Offer, on: Core.Target)
        /// One of Reopen's sections, by its title.
        case section(String)
        /// What the chosen row's menu does first.
        case usual
        /// A section of Slack's, and the view's menu over it.
        case slackSection(String), sectionMenu(String)
        case slackReply
        /// A picture or a video of the chosen thread, to be shown.
        case play(file: String)
        case viewMenu(Core.ViewId)
        case filter, read
        case scroll(Int)
        case fits(last: Int, rows: Int)
        /// The pane beside starts with this line in view.
        case startAt(Int)
        /// How many rows the list has room for.
        case rows(Int)
        case views(Double)
        case list(Double)
        /// The widest what is beside a list that takes the rest may be.
        case mostBeside(Double)
        case open(URL)
        /// A day of Reminders' month, and a month on or back.
        case day(Date), month(Int)
        case goTo(Core.TabId)
        case changeReminder, remindOnDay
        /// A category of Settings', by its first option.
        case category(String)
        /// An option of Settings' turned on or off, or its menu opened.
        case flip(option: String), change(option: String)
        /// An item a card of Autopilot's waits on, by its place among them.
        case blocker(row: String, at: Int)
        /// The web page beside is in the window.
        case pagePlaced
        case calendarDay(by: Int), calendarToday
        /// An option of the chosen item's menu, by its name and what tells it
        /// from another of that name.
        case option(String, String)
        /// Answers the chosen event's invitation.
        case reply(Core.EventReply)
        /// A node of the Work map pressed, or its menu opened.
        case node(String), nodeMenu(String)
        /// Something offered of the chosen item, by its own button.
        case offered(Core.Offer)
        case merged(of: String)
        case zoom(SiteZooms.Step), pinch(Double, at: CGPoint), pan(CGSize), fitMap
        case mapWindow(CGSize)
    }

    @ObservedObject var model: MissionControlModel
    let pictures: Pictures
    let act: (Act) -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let control = model.control
        // How long ago each thing was goes on by itself.
        TimelineView(.everyMinute) { clock in
            HStack(spacing: 0) {
                SourceList(control: control, act: act).frame(width: control.widths.views)
                Edge(width: control.widths.views) { act(.views($0)) }
                VStack(spacing: 0) {
                    ViewBar(control: control, line: control.line(of: control.front, now: clock.date), act: act)
                    Divider()
                    if let several = control.several {
                        cells(several)
                    } else {
                        if let note = control.note(of: control.front) {
                            told(note).padding(.horizontal, Scale.wide).padding(.vertical, Scale.space)
                            Divider()
                        }
                        alone
                    }
                    Divider()
                    foot
                }
            }
            .environment(\.minute, .now)
        }
        .font(.system(size: Scale.text))
        .background(Color(nsColor: .windowBackgroundColor))
        .environment(\.look, Look(theme: scheme == .dark ? .dark : .light))
        .environment(\.openURL, OpenURLAction { url in
            act(.open(url))
            return .handled
        })
        .ignoresSafeArea()
    }

    @ViewBuilder private var alone: some View {
        let (control, view) = (model.control, model.control.front)
        let listing = control.listing(of: view)
        let beside = control.isBeside(listing)
        if view == MissionControl.calendar, control.calendarDays != nil {
            CalendarView(control: control, listing: listing, answering: model.answering, act: act)
        } else if view == MissionControl.routines, control.says(view) == nil {
            RoutinesView(control: control, listing: listing, act: act)
        } else if control.showsMap, control.says(view) == nil {
            WorkMapView(control: control, listing: listing, act: act)
        } else if control.showsCategories {
            SettingsView(control: control, form: control.settingsForm(of: listing), chosen: listing.chosen?.id, act: act)
        } else if view == MissionControl.keys, control.says(view) == nil {
            KeysView(control: control, listing: listing, act: act)
        } else if control.showsMonth {
            GeometryReader { room in
                let width = min(control.widths.list(view), max(240, room.size.width - 300))
                HStack(spacing: 0) {
                    ViewItems(control: control, view: view, listing: listing, act: act).frame(width: width)
                    Edge(width: width) { act(.list($0)) }
                    RemindersBeside(control: control, act: act)
                }
            }
        } else if view == MissionControl.usage, control.says(view) == nil, let board = UsageBoard(control, listing) {
            UsageView(control: control, board: board, act: act)
        } else if view == MissionControl.resources, control.says(view) == nil {
            ResourcesView(control: control, listing: listing, reply: control.reading.flatMap(model.read), act: act)
        } else if view == MissionControl.autopilot {
            GeometryReader { room in
                HStack(spacing: 0) {
                    MissionAutopilotView(control: control, listing: listing, act: act)
                    if let beside {
                        // Never more than the board keeps.
                        let width = min(control.besideWidth, room.size.width / 2)
                        Edge(width: width, isAtRight: true) { act(.list($0)) }
                        self.beside(beside, in: listing).frame(width: width)
                    }
                }
                .onChange(of: room.size.width / 2, initial: true) { _, now in act(.mostBeside(now)) }
            }
        } else if view == MissionControl.prs {
            prs(listing)
        } else if control.isTable(view), control.says(view) == nil {
            ReopenView(
                control: control, listing: listing, screen: listing.chosen.flatMap { model.screen(of: $0.id) },
                act: act)
        } else if control.showsSlack {
            SlackView(
                control: control, listing: listing, reply: control.reading.flatMap(model.read), pictures: model.pictures,
                act: act)
        } else if view == MissionControl.tickets {
            tickets(listing)
        } else {
            GeometryReader { room in
                // A narrow window leaves the pane beside its part.
                let width = min(control.widths.list(view), max(240, room.size.width - 240))
                HStack(spacing: 0) {
                    ViewItems(control: control, view: view, listing: listing, act: act)
                        .frame(width: beside == nil ? nil : width)
                    if let beside {
                        Edge(width: width) { act(.list($0)) }
                        self.beside(beside, in: listing)
                            .id([AnyHashable(control.reading), AnyHashable(listing.chosen?.inbox?.news.comment)])
                    }
                }
            }
        }
    }

    private func prs(_ listing: MissionControl.Listing) -> some View {
        let control = model.control
        return GeometryReader { room in
            // The board keeps half of the room, however wide the PR was made.
            let width = min(control.besideWidth, room.size.width / 2)
            HStack(spacing: 0) {
                ViewItems(control: control, view: MissionControl.prs, listing: listing, act: act)
                if case .whole(let reading) = control.isBeside(listing) {
                    Edge(width: width, isAtRight: true) { act(.list($0)) }
                    let (page, words) = prPage(model.read(of: reading), in: listing)
                    PrPane(
                        page: page, words: words, scroll: control.beside, hasKeys: control.focus == .beside,
                        pictures: pictures, act: act
                    )
                    .frame(width: width).id(reading)
                }
            }
            .onChange(of: room.size.width / 2, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    /// The chosen PR's page, or what is said in its place.
    private func prPage(_ reply: Core.Reply?, in listing: MissionControl.Listing) -> (WorkPage?, String) {
        switch reply {
        case .pr(let whole): (model.control.prPage(whole, chosenIn: listing), "")
        case .refused(let why): (nil, why)
        default: (nil, "Loading…")
        }
    }

    @ViewBuilder private func beside(_ beside: MissionControl.Beside, in listing: MissionControl.Listing) -> some View {
        let hasKeys = model.control.focus == .beside
        switch beside {
        case .whole(let wanted): reading(wanted, in: listing).id(wanted)
        case .page:
            Group {
                if let page = model.page {
                    PageBeside(page: page) { act(.pagePlaced) }
                } else {
                    Text("Loading…").foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).modifier(Ring(isOn: hasKeys, radius: 0))
        case .nothing(let words):
            Text(words).foregroundStyle(.secondary).padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .modifier(Ring(isOn: hasKeys, radius: 0))
                .contentShape(Rectangle()).onTapGesture { act(.read) }
        }
    }

    @ViewBuilder private func reading(_ reading: Core.Wanted, in listing: MissionControl.Listing) -> some View {
        let (reply, control) = (model.read(of: reading), model.control)
        let hasKeys = control.focus == .beside
        if case .checkLog(_, let id) = reading, let run = listing.chosen?.ci?.run,
            let check = run.failed.first(where: { $0.id == id })
        {
            CheckLogPane(
                run: run, check: check, reply: reply, scroll: control.beside, hasKeys: hasKeys, act: act)
        } else if let pr = control.landingPr(chosenIn: listing) {
            LandingPane(pr: pr, reply: reply, scroll: control.beside, hasKeys: hasKeys, act: act)
        } else if let inbox = listing.chosen?.inbox {
            InboxTicketPane(
                inbox: inbox, reply: reply, scroll: control.beside, hasKeys: hasKeys, pictures: pictures, act: act)
        } else if case .ticket = reading {
            TicketPane(
                reply: reply, scroll: control.beside, hasKeys: hasKeys, pictures: pictures, act: act)
        } else if case .notice = reading, let row = listing.chosen, let source = row.notice {
            if let (event, day) = control.meeting(chosenIn: listing) {
                let buttons = if case .notice(let whole) = reply { whole.buttons } else { [Core.NoticeButton]() }
                let its = [row.shown, .item(view: MissionControl.calendar, item: event.item)]
                NoticeOver(buttons: buttons, target: row.shown, act: act) {
                    EventPane(event: event, day: day, control: control, pending: .of(model.answering, to: its), act: act)
                }
                .onRightClick { act(source.menu) }
            } else {
                NoticePane(source: source, reply: reply, control: control, faces: model.pictures, act: act)
                    .onRightClick { act(source.menu) }
            }
        } else if let row = listing.chosen, let source = row.notice {
            let (page, words) = prPage(reply, in: listing)
            let news = model.prsNews.flatMap { $0.item == control.prsNews ? $0 : nil }
            NoticeOver(buttons: news?.buttons ?? [], target: row.shown, act: act) {
                PrPane(
                    page: page, words: words, scroll: control.beside, hasKeys: hasKeys, pictures: pictures,
                    menu: source.menu, act: act)
            }
        } else {
            ReadingPane(
                reply: reply, scroll: control.beside, hasKeys: hasKeys, pictures: pictures, act: act)
        }
    }

    private func tickets(_ listing: MissionControl.Listing) -> some View {
        let control = model.control
        return GeometryReader { room in
            // The board keeps half of the room, however wide the ticket was made.
            let most = room.size.width / 2
            let width = min(control.besideWidth, most)
            HStack(spacing: 0) {
                ViewItems(control: control, view: MissionControl.tickets, listing: listing, act: act)
                if case .whole(let reading) = control.isBeside(listing) {
                    Edge(width: width, isAtRight: true) { act(.list($0)) }
                    TicketPane(
                        reply: model.read(of: reading), scroll: control.beside, hasKeys: control.focus == .beside,
                        pictures: pictures, act: act
                    )
                    .frame(width: width).id(reading)
                }
            }
            .onChange(of: most, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    private func cells(_ several: MissionControl.Several) -> some View {
        HStack(spacing: Scale.hairline) {
            ForEach(several.columns, id: \.self) { column in
                VStack(spacing: Scale.hairline) { ForEach(column, id: \.self) { cell($0) } }
            }
        }
        .background(.separator)
    }

    private func cell(_ view: Core.ViewId) -> some View {
        let control = model.control
        let isFront = control.front == view
        return VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(control.title(of: view)).fontWeight(.semibold)
                    .foregroundStyle(isFront ? Color.accentColor : .primary)
                Spacer(minLength: Scale.space)
                ViewLine(control: control, view: view)
            }
            .padding(.horizontal, Scale.wide).padding(.top, Scale.pad)
            // It only gives the view the keys, so the arrow stays.
            .contentShape(Rectangle()).onTapGesture { act(.show(view)) }
            if let note = control.note(of: view) { told(note).padding(.horizontal, Scale.wide).padding(.top, Scale.lead) }
            if view == MissionControl.calendar, let day = control.shownDay {
                DayView(control: control, day: day, listing: control.listing(of: view), act: act)
            } else {
                ViewItems(control: control, view: view, listing: control.listing(of: view), act: act)
            }
        }
        .opacity(isFront ? 1 : 0.7)
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private func told(_ note: String) -> some View {
        Text(note).font(.system(size: Scale.small)).foregroundStyle(.secondary).textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
    }

    private var foot: some View {
        let (control, front) = (model.control, model.control.front)
        let isTable = control.isTable(front)
        let tableKeys = ["Actions, reopening it first ↩", "Section ⇥", "Move j k", "Search /", "The view's menu m"]
        let own: [String] =
            switch control.reading {
            case .checkLog: ["Run or check j k", "Scroll the log J K", "Into the log ⌃W l"]
            case .ticket where front == MissionControl.inbox:
                ["Move j k", "Scroll the ticket J K", "Into the ticket ⌃W l"]
            default:
                switch front {
                case MissionControl.tabs: ["Go to a tab M-1–9"]
                case MissionControl.reminders where control.showsMonth: ["Day, week h j k l", "Month ⇧H ⇧L"]
                case MissionControl.settings:
                    (control.showsCategories ? ["Category h l", "Option j k"] : []) + ["Search every category /"]
                case MissionControl.usage: ["Tab or service j k", "Section ⇥"]
                case MissionControl.autopilot where control.isAlone: ["Column h l", "Card j k", "Into the page ⌃W l"]
                case MissionControl.routines: ["New routine n", "Pause or resume p", "Run now r"]
                case MissionControl.resources:
                    ["Move j k", "Open or close a tab h l"] + (control.isAlone ? ["Section ⇥"] : [])
                case MissionControl.keys where control.isAlone:
                    ["Group h l", "Key j k", "Filter keys, words, tags /"]
                case MissionControl.workMap where control.showsMap:
                    ["Node h j k l", "Zoom ⌘+ ⌘−", "Fit the window ⌘0", "Pan drag or scroll"]
                case MissionControl.notifications where control.isAlone: ["Move j k", "Source ⇥", "Into it ⌃W l"]
                case MissionControl.landing:
                    ["Move j k"] + (control.isAlone ? ["Repository ⇥"] : [])
                        + (control.reading == nil ? [] : ["Into the checks ⌃W l"])
                case MissionControl.prs where control.isAlone:
                    ["Column h l", "Card j k", "Scroll the PR J K", "Into the PR ⌃W l"]
                case MissionControl.calendar where control.calendarDays != nil: ["Event j k", "Day h l"]
                case MissionControl.slack where control.showsSlack:
                    ["Move j k", "Section, threads, thread h l"] + (control.slackReply == nil ? [] : ["Reply ⇥"])
                case MissionControl.tickets where control.isAlone:
                    ["Column h l", "Card j k"]
                        + (control.reading == nil ? [] : ["Scroll the ticket J K", "Into the ticket ⌃W l"])
                default: []
                }
            }
        let actions =
            switch front {
            case MissionControl.inbox: "Actions, marks it read ↩"
            case MissionControl.settings: "Its choices ↩"
            default: "Actions ↩"
            }
        let keys = isTable ? tableKeys : [actions] + own + ["The view's menu m", "Keys ?"]
        let panes = ["⌃W, then h l w: panes"] + (control.canSkipSections ? ["j k: sections"] : [])
        return Text(
            (control.isChoosingPane ? panes : keys)
                .joined(separator: " · ").replacingOccurrences(of: "M-1", with: "M-1".withMacKeys)
        )
        .font(.system(size: Scale.small)).foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Scale.wide).frame(height: Scale.foot)
    }
}

extension Core.ItemState {
    /// The accent marks only what is chosen, so nothing is told by it.
    var color: Color {
        switch self {
        case .needsYou: Color(nsColor: .systemOrange)
        case .landing: Color(nsColor: .systemPurple)
        case .passed: Color(nsColor: .systemGreen)
        case .failed: Color(nsColor: .systemRed)
        case .working, .idle: .secondary
        }
    }
}

/// An edge dragged to give what is at its left, or its right, another width.
struct Edge: View {
    let width: Double
    /// Whether what it resizes is at its right instead.
    var isAtRight = false
    let resize: (Double) -> Void
    @State private var from: Double?

    var body: some View {
        Rectangle().fill(.separator).frame(width: 1).padding(.horizontal, Scale.track).contentShape(Rectangle())
            .onHover { ($0 ? NSCursor.resizeLeftRight : .arrow).set() }
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        let start = from ?? width
                        from = start
                        resize(start + (isAtRight ? -1 : 1) * drag.translation.width)
                    }
                    .onEnded { _ in from = nil })
    }
}

private struct SourceList: View {
    let control: MissionControl
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        ScrollViewReader { scroll in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(control.headings, id: \.title) { heading in
                        Text(heading.title).font(.system(size: Scale.small, weight: .semibold))
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, Scale.pad).frame(height: Scale.head).padding(.top, Scale.headGap)
                        ForEach(heading.views) { row($0) }
                    }
                }
                .padding(.horizontal, Scale.pad).padding(.top, Scale.top).padding(.bottom, Scale.pad)
            }
            .onChange(of: control.front) { _, now in scroll.scrollTo(now) }
        }
        .background(.bar)
    }

    private func row(_ view: MissionControl.Named) -> some View {
        let isLit = view.id == (control.named ?? control.front)
        let hasKeys = isLit && control.focus == .views
        let count: Color = view.hasFailed ? Core.ItemState.failed.color : Core.ItemState.needsYou.color
        return HStack {
            Text(view.title).fontWeight(.medium).lineLimit(1)
            Spacer(minLength: Scale.space)
            if view.needsYou > 0 {
                Text("\(view.needsYou)").font(.system(size: Scale.plain)).foregroundStyle(hasKeys ? .white : count)
            }
        }
        .foregroundStyle(hasKeys ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .padding(.horizontal, Scale.pad).frame(height: Scale.row)
        .background(
            hasKeys ? AnyShapeStyle(Color.accentColor) : isLit ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: Scale.round))
        .contentShape(Rectangle()).lit()
        .onClick { act(.show(view.id)) }
        .onRightClick { act(.viewMenu(view.id)) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isLit ? [.isButton, .isSelected] : .isButton)
    }
}

/// What one of several views says beside its title.
private struct ViewLine: View {
    let control: MissionControl
    let view: Core.ViewId
    @Environment(\.minute) private var minute

    var body: some View {
        Text(control.line(of: view, now: minute)).font(.system(size: Scale.small)).foregroundStyle(.secondary).lineLimit(1)
    }
}

private struct ViewBar: View {
    let control: MissionControl
    /// Given, so that how long ago it says goes on.
    let line: String
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        HStack(spacing: Scale.pad) {
            VStack(alignment: .leading, spacing: 0) {
                Text(control.barTitle).font(.system(size: Scale.title, weight: .semibold))
                if !line.isEmpty, line != control.says(control.front) {
                    Text(line).font(.system(size: Scale.small)).foregroundStyle(.secondary).lineLimit(1).help(line)
                }
            }
            Spacer(minLength: Scale.wide)
            if let naming = control.naming {
                HStack(spacing: Scale.space) {
                    Text("Go to").foregroundStyle(.secondary)
                    TypedText(typed: naming.typed, placeholder: "a view's name")
                }
                .frame(width: 220).pointed(.iBeam)
            }
            if control.front == MissionControl.routines {
                Button { act(.newRoutine) } label: {
                    HStack(spacing: Scale.space) {
                        Text("New Routine…").fontWeight(.medium)
                        Text("n").font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.tertiary)
                    }
                    .padding(.horizontal, Scale.pad).frame(height: Scale.field)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
                }
                .buttonStyle(Bare()).focusable(false).lit()
            }
            if control.front == MissionControl.usage {
                Segments(all: [false, true], chosen: control.isUsageOfWeek) { $0 ? "Week" : "Today" } choose: {
                    act(.usage(ofWeek: $0))
                }
            }
            if control.front == MissionControl.calendar, control.calendarDays != nil { DaySwitch(act: act) }
            filter
            Button { act(.viewMenu(control.front)) } label: {
                HStack(spacing: Scale.space) {
                    Image(systemName: "ellipsis")
                    Text("m").font(.system(size: Scale.small, weight: .medium)).opacity(0.7)
                }
                .foregroundStyle(.secondary).padding(.horizontal, Scale.pad).frame(height: Scale.field)
                .modifier(Ring(isOn: control.focus == .menu, radius: Scale.round))
            }
            .buttonStyle(Bare()).focusable(false).lit().accessibilityLabel("What to do with this view")
        }
        .padding(.leading, Scale.wide).padding(.trailing, Scale.pad).frame(height: Scale.top)
    }

    private var filter: some View {
        HStack {
            if control.isTable(control.front) {
                Image(systemName: "magnifyingglass").font(.system(size: Scale.small)).foregroundStyle(.secondary)
            }
            TypedText(typed: control.filter?.typed, placeholder: control.filterWords, hasKeys: control.isFiltering)
            if control.filter == nil {
                Text("/").font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.tertiary)
            }
        }
        .padding(.horizontal, Scale.pad).frame(width: control.isTable(control.front) ? 240 : 220, height: Scale.field)
        .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
        .modifier(Ring(isOn: control.isFiltering || control.focus == .filter, radius: Scale.round))
        .contentShape(Rectangle()).onTapGesture { act(.filter) }.pointed(.iBeam)
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isButton)
    }
}

struct Ring: ViewModifier {
    let isOn: Bool
    let radius: Double

    func body(content: Content) -> some View {
        content.overlay {
            RoundedRectangle(cornerRadius: radius)
                .strokeBorder(Color.accentColor.opacity(isOn ? 1 : 0), lineWidth: 2.5).allowsHitTesting(false)
        }
    }
}

/// A view's items under its headings, over them what it holds, and in their
/// place what it says while it has none.
private struct ViewItems: View {
    @Environment(\.minute) private var minute
    let control: MissionControl
    let view: Core.ViewId
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void
    /// Given anew each time it is made, so that how long ago a card says goes on.
    var now = Date.now

    var body: some View {
        let sections = listing.sections
        let (prs, tickets) = (control.prsBoard(of: view, listing), control.ticketsBoard(of: view, listing, now: now))
        let isBoard = control.isBoard(view) || prs != nil || tickets != nil
        GeometryReader { room in
            ScrollViewReader { scroll in
                ScrollView(isBoard ? [.horizontal, .vertical] : .vertical) {
                    VStack(alignment: .leading, spacing: Scale.pad) {
                        if let says = control.says(view) {
                            Text(says.withMacKeys).foregroundStyle(.secondary).textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: 520, alignment: .leading).padding(Scale.pad)
                        }
                        if let holds = control.parts.views[view]?.holds,
                            ![MissionControl.landing, MissionControl.resources, MissionControl.keys].contains(view)
                        {
                            HoldsView(holds: holds, tabs: control.parts.tabs)
                        }
                        if sections.isEmpty, view == control.front, control.filter != nil {
                            Text("Nothing matches").foregroundStyle(.secondary).padding(Scale.pad)
                        }
                        if let prs {
                            PrsBoardView(
                                board: prs, chosen: listing.chosen?.id, room: room.size.width - 2 * Scale.pad, mouse: mouse)
                        } else if let tickets {
                            TicketsBoardView(
                                board: tickets, chosen: listing.chosen?.id, room: room.size.width - 2 * Scale.pad, mouse: mouse)
                        } else if isBoard {
                            board(sections, in: room.size.width)
                        } else if let landing = control.landing(of: listing, in: view) {
                            LandingList(
                                repositories: landing, chosen: view == control.front ? listing.chosen?.id : nil,
                                hasKeys: hasKeys, mouse: item)
                        } else if view == MissionControl.reminders {
                            reminders(sections)
                        } else {
                            list(sections)
                        }
                    }
                    .padding(Scale.pad)
                    .frame(
                        minWidth: room.size.width, minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(view)) })
                }
                .onChange(of: listing.chosen?.id, initial: true) { _, now in
                    if let now { scroll.scrollTo(now) }
                }
            }
            .onChange(of: rows(room.size.height, isBoard), initial: true) { _, now in
                if view == control.front { act(.rows(now)) }
            }
        }
    }

    private func rows(_ height: Double, _ isBoard: Bool) -> Int {
        max(1, Int(height / (isBoard ? Scale.card + Scale.gap : view == MissionControl.notifications ? Scale.tab + Scale.wide : Scale.tab)))
    }

    private func board(_ sections: [MissionControl.Section], in room: Double) -> some View {
        let count = Double(max(1, sections.count))
        let width = max(210, (room - 2 * Scale.pad - Scale.gap * (count - 1)) / count)
        return HStack(alignment: .top, spacing: Scale.gap) {
            ForEach(sections, id: \.title) { section in
                VStack(alignment: .leading, spacing: Scale.gap) {
                    SectionTitle(section: section).padding(.horizontal, Scale.space)
                    ForEach(section.rows) { row in
                        TabCard(row: row, isChosen: isChosen(row)).modifier(item(row))
                    }
                }
                .frame(width: width)
            }
        }
    }

    private func list(_ sections: [MissionControl.Section]) -> some View {
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
                if !section.title.isEmpty, view != MissionControl.notifications {
                    SectionTitle(section: section).padding(.horizontal, Scale.pad).frame(height: Scale.head).padding(.top, Scale.headGap)
                }
                ForEach(Array(section.parts.enumerated()), id: \.offset) { _, part in
                    if let title = part.title { PartTitle(title: title, count: part.rows.count) }
                    ForEach(part.rows) { row in
                        Group {
                            if let ci = row.ci {
                                CiRunRow(row: row, ci: ci, isChosen: isChosen(row), hasKeys: hasKeys)
                            } else if let inbox = row.inbox {
                                InboxRowView(row: row, inbox: inbox, isChosen: isChosen(row), hasKeys: hasKeys)
                            } else if let notice = row.notice {
                                let time = row.time ?? notice.heading?.newest.time
                                NoticeRowView(
                                    row: row, notice: notice, age: time.map { Core.age($0, now: minute) } ?? "",
                                    isChosen: isChosen(row), isOpen: isChosen(row) && !control.isAlone,
                                    hasKeys: hasKeys)
                            } else {
                                ItemRow(row: row, isChosen: isChosen(row), hasKeys: hasKeys)
                            }
                        }
                        .modifier(item(row)).allowsHitTesting(!row.isPassedOver).disabled(row.isPassedOver)
                    }
                }
            }
            if view == MissionControl.inbox, !sections.isEmpty {
                Text(MissionControl.inboxFoot).font(.system(size: Scale.small)).foregroundStyle(.secondary).padding(Scale.pad)
            }
        }
    }

    @ViewBuilder private func reminders(_ sections: [MissionControl.Section]) -> some View {
        if !sections.isEmpty { RemindersTitle(count: sections.reduce(0) { $0 + $1.rows.count }) }
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(sections, id: \.title) { section in
                SectionTitle(section: section).font(.system(size: Scale.small)).padding(.horizontal, Scale.pad).frame(height: Scale.head)
                    .padding(.top, Scale.headGap)
                ForEach(section.rows) { row in
                    ReminderRow(row: row, isChosen: isChosen(row), hasKeys: hasKeys).modifier(item(row))
                }
            }
        }
    }

    private var hasKeys: Bool { view == control.front && control.focus == .list }

    private func isChosen(_ row: MissionControl.Row) -> Bool {
        view == control.front && listing.chosen?.id == row.id
    }

    private func item(_ row: MissionControl.Row) -> ItemMouse { mouse(row.id) }

    private func mouse(_ id: String) -> ItemMouse {
        ItemMouse(
            id: id, isChosen: view == control.front && listing.chosen?.id == id,
            press: { act(.press(row: id, in: view)) }, menu: { act(.rowMenu(row: id, in: view)) })
    }
}

struct ItemMouse: ViewModifier {
    let id: String
    let isChosen: Bool
    let press: () -> Void
    let menu: () -> Void

    func body(content: Content) -> some View {
        content.contentShape(Rectangle()).lit().onClick(press).onRightClick(menu).id(id)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
    }
}

private struct SectionTitle: View {
    let section: MissionControl.Section

    var body: some View {
        HStack {
            Text(section.title).fontWeight(.semibold)
            Spacer(minLength: Scale.space)
            Text("\(section.count)").fontWeight(.medium)
        }
        .foregroundStyle(section.state.color)
    }
}

private struct PartTitle: View {
    let title: String
    let count: Int

    var body: some View {
        HStack {
            Text(title).lineLimit(1)
            Spacer(minLength: Scale.space)
            Text("\(count)")
        }
        .font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.secondary)
        .padding(.horizontal, Scale.pad).frame(height: Scale.row)
    }
}

private struct TabCard: View {
    let row: MissionControl.Row
    let isChosen: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.lead) {
            HStack(alignment: .firstTextBaseline) {
                Text(row.title).fontWeight(.semibold).lineLimit(1)
                Spacer(minLength: Scale.space)
                if let number = row.number {
                    Text(number < 10 ? "M-\(number)".withMacKeys : "\(number)")
                        .font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.tertiary)
                }
            }
            ForEach(Array(row.under.enumerated()), id: \.offset) { _, line in
                Text(line).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(Scale.cardPad).frame(height: Scale.card)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
        .modifier(Ring(isOn: isChosen, radius: Scale.corner))
    }
}

private struct ItemRow: View {
    let row: MissionControl.Row
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        let isLit = isChosen && hasKeys
        HStack(spacing: Scale.pad) {
            if let number = row.number { Text("\(number)").monospacedDigit().opacity(0.6) }
            VStack(alignment: .leading, spacing: Scale.lead) {
                Text(row.title.withMacKeys).fontWeight(.medium).lineLimit(1)
                ForEach(row.under, id: \.self) { line in
                    Text(line.withMacKeys).font(.system(size: Scale.small)).opacity(isLit ? 0.85 : 0.6)
                        .lineLimit(isChosen ? 6 : 1).fixedSize(horizontal: false, vertical: isChosen)
                }
            }
            Spacer(minLength: Scale.space)
            Text(row.right).font(.system(size: Scale.small, weight: .medium)).monospacedDigit()
                .foregroundStyle(isLit ? .white : row.rightState?.color ?? .secondary)
        }
        .foregroundStyle(isLit ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .opacity(row.isDimmed ? (isLit ? 0.75 : 0.5) : 1)
        .padding(.horizontal, Scale.pad).padding(.vertical, Scale.track).frame(minHeight: row.under.isEmpty ? Scale.row : Scale.tab)
        .background(
            isLit ? AnyShapeStyle(Color.accentColor) : isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: Scale.round))
    }
}

/// The chosen PR or plan note, whole.
private struct ReadingPane: View {
    @Environment(\.look) private var look
    @Environment(\.openURL) private var openURL
    let reply: Core.Reply?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let pictures: Pictures
    let act: (MissionControlView.Act) -> Void

    private var shown: (title: String, facts: String, text: String?)? {
        switch reply {
        case .pr(let whole): (whole.pr.title, whole.pr.facts, whole.text)
        case .note(let whole): (whole.note.title, "", whole.plan.isEmpty ? "Nothing in it yet." : whole.plan)
        default: nil
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let shown {
                Text(shown.title).font(.system(size: Scale.title, weight: .bold)).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                Text(shown.facts).foregroundStyle(.secondary).padding(.top, shown.facts.isEmpty ? 0 : Scale.lead).padding(.bottom, Scale.wide)
                if let failing { Text(failing).foregroundStyle(Core.ItemState.failed.color).padding(.bottom, Scale.wide) }
                text(shown.text)
                Button { act(.itemMenu) } label: {
                    HStack(spacing: Scale.space) {
                        Text("Actions…").fontWeight(.medium)
                        Text("↩").opacity(0.7)
                    }
                    .padding(.horizontal, Scale.wide).frame(height: Scale.field)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
                }
                .buttonStyle(Bare()).focusable(false).lit().padding(.top, Scale.wide)
            } else if case .refused(let why) = reply {
                Text(why).foregroundStyle(.secondary).textSelection(.enabled)
            } else {
                Text("Loading…").foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    /// The checks that failed, by name.
    private var failing: String? {
        guard case .pr(let whole) = reply else { return nil }
        let failed = whole.checks.filter { $0.state == .failed }.map(\.name)
        return failed.isEmpty ? nil : "Failing: \(failed.joined(separator: ", "))"
    }

    /// Why there is no text yet.
    private var unread: String {
        let read: Core.Read? = if case .pr(let whole) = reply { whole.pr.read } else { nil }
        if read?.reading == true { return "Reading its description…" }
        return read?.failed ?? "Its description hasn't been read yet."
    }

    @ViewBuilder private func text(_ text: String?) -> some View {
        if let text, !text.isEmpty {
            GeometryReader { room in
                ScrolledText(
                    top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                    fits: { act(.fits(last: $0, rows: $1)) }
                ) {
                    MarkdownView(text: text, diagrams: [], pictures: pictures)
                        // A hosting view of its own, which takes none of these.
                        .environment(\.look, look).environment(\.openURL, openURL)
                        .padding(.trailing, Scale.pad)
                        .frame(width: room.size.width, alignment: .topLeading)
                }
            }
        } else {
            Text(text == nil ? unread : "No description")
                .foregroundStyle(.secondary)
            Spacer(minLength: 0)
        }
    }
}

/// What Usage and Autopilot hold beside their items.
private struct HoldsView: View {
    let holds: Core.ViewHolds
    let tabs: [Core.TabId: Core.Tab]

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.wide) {
            switch holds {
            case .usage(let usage): show(usage)
            case .autopilot(let run?): show(run)
            case .autopilot(nil), .landing, .resources, .calendar, .keys, .workMap: EmptyView()
            }
        }
        .padding(Scale.pad).frame(maxWidth: 620, alignment: .leading)
    }

    @ViewBuilder private func show(_ usage: Core.Usage) -> some View {
        ForEach(usage.limits, id: \.key) { limit in
            let state: Core.ItemState =
                switch limit.state {
                case .fine: .passed
                case .near: .needsYou
                case .reached: .failed
                }
            Meter(
                name: limit.name, used: limit.used, color: state.color,
                line: [
                    "\(Int(limit.used.rounded()))% used",
                    limit.pace.map { "\(Int($0.rounded()))% by its reset at this pace" },
                    limit.resetsAt.map { "resets \(Core.when($0))" },
                ])
        }
        Fact(name: "Spent today", words: Core.dollars(usage.spentToday))
        Fact(name: "Spent this week", words: Core.dollars(usage.spentThisWeek))
    }

    @ViewBuilder private func show(_ run: Core.AutopilotRun) -> some View {
        let state =
            run.paused ? "Paused\(run.pausedAt.map { " · \(Core.when($0))" } ?? "")" : run.away ? "Away" : "Running"
        Fact(name: state, words: run.note)
        if let held = run.held { Text(held).foregroundStyle(Core.ItemState.failed.color) }
        if !run.said.isEmpty { Text(run.said).foregroundStyle(.secondary).textSelection(.enabled) }
        if let limit = run.spendLimit {
            Meter(
                name: "Spent today", used: run.spent / limit * 100,
                color: (run.spent < limit ? Core.ItemState.passed : .failed).color,
                line: ["\(Core.dollars(run.spent)) of \(Core.dollars(limit))"])
        } else {
            Fact(name: "Spent today", words: Core.dollars(run.spent))
        }
        if let weekly = run.weekly {
            Meter(
                name: "The week's limit", used: weekly.used, color: Core.ItemState.failed.color,
                line: [
                    "\(Int(weekly.used.rounded()))% used, stops at \(Int(weekly.limit.rounded()))%",
                    "resets \(Core.when(weekly.resetsAt))",
                ])
        }
        Fact(name: "Landed today", words: "\(run.landedToday)")
        if !run.doneBy.isEmpty { Fact(name: "Done by", words: run.doneBy) }
        Fact(name: "Tabs open", words: "\(run.tabs.count) of \(run.tabsAtOnce) at once")
        ForEach(run.tabs, id: \.tab) { one in
            let name = tabs[one.tab].map { "\($0.number) \($0.name)" } ?? "A tab"
            let started = one.started.map { Core.when($0) }
            Fact(name: name, words: [one.group, started].compactMap { $0 }.joined(separator: " · "))
                .padding(.leading, Scale.wide).font(.system(size: Scale.plain))
        }
    }
}

private struct Fact: View {
    let name: String
    let words: String

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(name).fontWeight(.medium).lineLimit(1)
            Spacer(minLength: Scale.wide)
            Text(words).foregroundStyle(.secondary).monospacedDigit().lineLimit(2)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct Meter: View {
    let name: String
    /// In percent.
    let used: Double
    let color: Color
    let line: [String?]

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.space) {
            Fact(name: name, words: line.compactMap { $0 }.joined(separator: " · "))
            GeometryReader { room in
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Capsule().fill(color).frame(width: room.size.width * min(max(used / 100, 0), 1))
                }
            }
            .frame(height: Scale.meter)
        }
    }
}
