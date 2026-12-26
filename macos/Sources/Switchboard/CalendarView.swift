import AppKit
import SwiftUI
import SwitchboardKit

private struct MinuteKey: EnvironmentKey { static let defaultValue = Date.now }

extension EnvironmentValues {
    /// When what tells the time was last drawn, at least once a minute.
    var minute: Date {
        get { self[MinuteKey.self] }
        set { self[MinuteKey.self] = newValue }
    }
}

extension Date {
    fileprivate var millis: Core.Millis { Core.Millis(timeIntervalSince1970 * 1000) }
}

/// Mission control's Calendar (board 260): the day as a timeline, and the
/// chosen event beside it.
struct CalendarView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let answering: MissionControlModel.Answering?
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        if let day = control.shownDay {
            GeometryReader { room in
                let width = min(control.besideWidth, room.size.width * 0.6)
                HStack(spacing: 0) {
                    DayView(control: control, day: day, listing: listing, act: act)
                    if let event = day.events.first(where: { $0.item == listing.chosen?.id }) {
                        // Its width is what is at its right.
                        Edge(width: width, isAtRight: true) { act(.list($0)) }
                        EventPane(event: event, day: day, control: control, pending: .of(answering, to: [.item(view: MissionControl.calendar, item: event.item)]), act: act)
                            .frame(width: width).id("\(day.date) \(event.item)")
                    }
                }
                .onChange(of: room.size.width * 0.6, initial: true) { _, now in act(.mostBeside(now)) }
            }
        }
    }
}

/// The day before, today and the day after.
struct DaySwitch: View {
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        HStack(spacing: 0) {
            step("chevron.left", "The day before") { act(.calendarDay(by: -1)) }
            Button { act(.calendarToday) } label: {
                Text("Today").fontWeight(.medium).padding(.horizontal, Scale.pad).frame(height: Scale.row)
            }
            .buttonStyle(Bare()).focusable(false).lit()
            step("chevron.right", "The day after") { act(.calendarDay(by: 1)) }
        }
        .padding(Scale.track).background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
    }

    private func step(_ symbol: String, _ words: String, _ move: @escaping () -> Void) -> some View {
        Button(action: move) {
            Image(systemName: symbol).font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.secondary)
                .frame(width: Scale.field, height: Scale.row)
        }
        .buttonStyle(Bare()).focusable(false).lit().accessibilityLabel(words)
    }
}

extension Core.Event {
    fileprivate var isUnanswered: Bool { you == .notAnswered }

    /// A color of its own, the same each time it is drawn: gray for time you
    /// keep to yourself, orange for one that waits for your answer.
    fileprivate var color: Color {
        if isUnanswered { return Color(nsColor: .systemOrange) }
        if you == .yours, attendees.isEmpty { return Color(nsColor: .systemGray) }
        let colors: [NSColor] = [.systemBlue, .systemPurple, .systemGreen, .systemTeal, .systemPink]
        return Color(nsColor: colors[title.unicodeScalars.reduce(0) { $0 + Int($1.value) } % colors.count])
    }
}

/// A day: its all-day events, its hours and its events at their times.
struct DayView: View {
    let control: MissionControl
    let day: Core.CalendarDay
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void

    @Environment(\.minute) private var minute

    private static let gutter = 58.0
    private static let top = Scale.pad
    /// The least an hour is, where the shortest events in one lane don't meet.
    private static let least = Double(60 / DayTimeline.roomed) * (Scale.button + Scale.lead)

    var body: some View {
        // Those a filter leaves.
        let rows = Set(listing.sections.flatMap(\.rows).map(\.id))
        let clock = DayClock()
        let timeline = DayTimeline(
            day.events.filter { rows.contains($0.item) }, on: day.date, isToday: control.isOnToday,
            now: minute.millis, clock: clock)
        VStack(alignment: .leading, spacing: 0) {
            if let says { Text(says.withMacKeys).foregroundStyle(.secondary).textSelection(.enabled).padding(Scale.pad) }
            if rows.isEmpty, isInFront, control.filter != nil {
                Text("Nothing matches").foregroundStyle(.secondary).padding(Scale.pad)
            }
            if !timeline.allDay.isEmpty { allDay(timeline.allDay, isOver: timeline.isOver) }
            GeometryReader { room in
                let hours = Double(timeline.hours.count - 1)
                let hour = min(max((room.size.height - 2 * Self.top) / hours, Self.least), 80)
                ScrollViewReader { scroll in
                    ScrollView {
                        grid(timeline, hour: hour, width: room.size.width, clock: clock)
                            .frame(width: room.size.width, height: hours * hour + 2 * Self.top, alignment: .topLeading)
                            .frame(minHeight: room.size.height, alignment: .top)
                            .background(RightClick { act(.viewMenu(MissionControl.calendar)) })
                    }
                    .onChange(of: listing.chosen?.id, initial: true) { _, now in
                        if let now { scroll.scrollTo(now) }
                    }
                }
                .onChange(of: Int(room.size.height / hour), initial: true) { _, now in
                    if isInFront { act(.rows(max(1, now))) }
                }
            }
        }
        .padding(.top, Scale.space)
    }

    private var isInFront: Bool { control.front == MissionControl.calendar }

    /// A day with nothing on it says so by its hours.
    private var says: String? {
        if !control.isOnToday { return day.wrong }
        let standing = control.parts.views[MissionControl.calendar]?.standing
        return standing?.type == .empty ? nil : control.says(MissionControl.calendar)
    }

    private func isChosen(_ event: Core.Event) -> Bool { isInFront && listing.chosen?.id == event.item }

    private func mouse(_ event: Core.Event) -> ItemMouse {
        ItemMouse(
            id: event.item, isChosen: isChosen(event),
            press: { act(.press(row: event.item, in: MissionControl.calendar)) },
            menu: { act(.rowMenu(row: event.item, in: MissionControl.calendar)) })
    }

    private func allDay(_ events: [Core.Event], isOver: Bool) -> some View {
        HStack(alignment: .top, spacing: 0) {
            Text("all day").font(.system(size: Scale.small)).foregroundStyle(.secondary)
                .frame(width: Self.gutter - Scale.wide, height: Scale.button, alignment: .trailing)
                .padding(.trailing, Scale.wide + Scale.fieldGap)
            VStack(spacing: Scale.lead) {
                ForEach(events, id: \.item) { event in
                    Text(event.title).font(.system(size: Scale.plain, weight: .semibold)).lineLimit(1)
                        .padding(.horizontal, Scale.pad).frame(maxWidth: .infinity, minHeight: Scale.button, alignment: .leading)
                        .modifier(EventFill(event: event))
                        .opacity(isOver && !isChosen(event) ? 0.5 : 1)
                        .modifier(Ring(isOn: isChosen(event), radius: Scale.round))
                        .modifier(mouse(event))
                }
            }
        }
        .padding(.trailing, Scale.wide).padding(.bottom, Scale.space)
    }

    private func grid(_ timeline: DayTimeline, hour: Double, width: Double, clock: DayClock) -> some View {
        let first = timeline.hours.lowerBound
        let place = { (minute: Int) in Self.top + (Double(minute) / 60 - Double(first)) * hour }
        let area = max(0, width - Self.gutter - Scale.fieldGap - Scale.wide)
        return ZStack(alignment: .topLeading) {
            ForEach(Array(timeline.hours), id: \.self) { at in
                HStack(spacing: Scale.pad) {
                    Text(clock.hour(at)).font(.system(size: Scale.small)).foregroundStyle(.secondary)
                        .frame(width: Self.gutter - Scale.wide, alignment: .trailing)
                    Rectangle().fill(.separator).frame(height: 1)
                }
                .frame(height: Scale.pill).padding(.top, place(at * 60) - Scale.pill / 2)
                .accessibilityHidden(true)
            }
            ForEach(timeline.blocks) { block in
                let lane = area / Double(block.lanes)
                let height = max(Scale.button, place(block.bottom) - place(block.top) - Scale.lead)
                EventBlock(block: block, isChosen: isChosen(block.event), height: height)
                    .frame(width: max(0, lane - (block.lanes > 1 ? Scale.lead : 0)), height: height)
                    .modifier(mouse(block.event))
                    .padding(.top, place(block.top) + Scale.hairline)
                    .padding(.leading, Self.gutter + Scale.fieldGap + Double(block.lane) * lane)
            }
            if let now = timeline.now {
                NowLine(time: clock.time(minute.millis), gutter: Self.gutter)
                    .padding(.top, place(now) - Scale.pill / 2).allowsHitTesting(false)
            }
        }
    }
}

/// An event's color behind it, or an outline while it waits for your answer.
private struct EventFill: ViewModifier {
    let event: Core.Event

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Scale.round)
        content
            .background(event.isUnanswered ? .clear : event.color.opacity(0.22))
            // The hours' lines stay out of it.
            .background(Color(nsColor: .windowBackgroundColor))
            .clipShape(shape)
            .overlay {
                if event.isUnanswered {
                    shape.strokeBorder(event.color, style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                }
            }
    }
}

private struct EventBlock: View {
    let block: DayTimeline.Block
    let isChosen: Bool
    let height: Double

    var body: some View {
        let event = block.event
        let title = Text(event.title).fontWeight(.semibold)
        let line = Text(block.line).foregroundStyle(.secondary)
        Group {
            if height >= Scale.tab {
                VStack(alignment: .leading, spacing: Scale.lead) {
                    title.lineLimit(1)
                    line.lineLimit(height >= Scale.tab + Scale.textLine ? 2 : 1)
                }
                .padding(.vertical, Scale.lead)
            } else {
                HStack(spacing: Scale.space) {
                    title
                    line
                }
                .lineLimit(1)
            }
        }
        .font(.system(size: Scale.plain))
        .padding(.leading, Scale.wide).padding(.trailing, Scale.pad)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: height >= Scale.tab ? .topLeading : .leading)
        .overlay(alignment: .leading) { event.color.frame(width: 4) }
        .modifier(EventFill(event: event))
        .opacity(block.isPast && !isChosen ? 0.5 : 1)
        .modifier(Ring(isOn: isChosen, radius: Scale.round))
    }
}

private struct NowLine: View {
    let time: String
    let gutter: Double

    var body: some View {
        let red = Color(nsColor: .systemRed)
        HStack(spacing: 0) {
            Text(time).font(.system(size: Scale.small, weight: .bold)).foregroundStyle(red)
                .padding(.leading, Scale.lead).background(Color(nsColor: .windowBackgroundColor))
                .frame(width: gutter - Scale.wide, alignment: .trailing).padding(.trailing, Scale.space)
            Circle().fill(red).frame(width: Scale.dot, height: Scale.dot)
            Rectangle().fill(red).frame(height: 2).padding(.trailing, Scale.wide)
        }
        .frame(height: Scale.pill)
        .accessibilityElement(children: .ignore).accessibilityLabel("Now, \(time)")
    }
}

/// The chosen event, whole.
struct EventPane: View {
    let event: Core.Event
    let day: Core.CalendarDay
    let control: MissionControl
    let pending: ReplySwitch.Pending
    let act: (MissionControlView.Act) -> Void
    @Environment(\.look) private var look
    @Environment(\.minute) private var minute
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let scroll = control.beside
        GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                EventDetail(event: event, day: day, control: control, now: minute.millis, pending: pending, act: act)
                    // A hosting view of its own, which takes none of these.
                    .environment(\.look, look).environment(\.colorScheme, scheme)
                    .padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                    .frame(width: room.size.width, alignment: .topLeading)
            }
        }
        .modifier(Ring(isOn: control.focus == .beside, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }
}

private struct EventDetail: View {
    let event: Core.Event
    let day: Core.CalendarDay
    let control: MissionControl
    let now: Core.Millis
    let pending: ReplySwitch.Pending
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        let clock = DayClock()
        VStack(alignment: .leading, spacing: 0) {
            Text(event.title).font(.system(size: Scale.title, weight: .bold)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text(event.when(on: day.date, now: now, clock: clock)).foregroundStyle(.secondary).padding(.top, Scale.lead)
            if let moved = event.moved(clock: clock) {
                Text(moved).foregroundStyle(Color(nsColor: .systemOrange)).padding(.top, Scale.lead)
            }
            links
            Heading(title: "Your Reply", right: pending.isOfThisOne ? "Answering…" : event.you.words)
            if event.canAnswer { ReplySwitch(reply: event.you, pending: pending, act: act) }
            if !event.attendees.isEmpty || event.organizer != nil { attendees }
            if !event.agenda.isEmpty {
                Heading(title: "Agenda")
                Text(event.agenda).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
                    .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
            }
            if !event.work.isEmpty {
                Heading(title: "From Your Work")
                ForEach(Array(event.work.enumerated()), id: \.offset) { _, work in WorkRow(work: work) }
            }
            if let next = day.next { NextDayRows(next: next, day: control.calendarDays?.day(next.date), clock: clock) }
        }
        .font(.system(size: Scale.text))
    }

    @ViewBuilder private var links: some View {
        if event.call != nil || event.link != nil {
            HStack(spacing: Scale.space) {
                if let call = event.call {
                    PaneButton(words: call.joins, isMain: true) { act(.option("open-link", call.link)) }
                }
                if let link = event.link {
                    PaneButton(words: "Open in Google Calendar", isMain: false) { act(.option("open-link", link)) }
                }
            }
            .padding(.top, Scale.wide)
        }
    }

    @ViewBuilder private var attendees: some View {
        let going = event.attendees.filter { $0.reply == .going }.count
        Heading(title: "Attendees", right: event.attendees.isEmpty ? "" : "\(going) going")
        // One the invitation doesn't list among them.
        if let organizer = event.organizer, !event.attendees.contains(where: \.organizes) {
            PersonRow(name: organizer, organizes: true)
        }
        ForEach(Array(event.attendees.enumerated()), id: \.offset) { _, one in AttendeeRow(attendee: one) }
    }
}

private struct Heading: View {
    let title: String
    var right = ""

    var body: some View {
        HStack {
            Text(title).fontWeight(.semibold)
            Spacer(minLength: Scale.space)
            Text(right).fontWeight(.medium)
        }
        .font(.system(size: Scale.small)).foregroundStyle(.secondary).padding(.top, Scale.wide).padding(.bottom, Scale.space)
    }
}

private struct PaneButton: View {
    let words: String
    let isMain: Bool
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            Text(words).fontWeight(.medium).lineLimit(1).padding(.horizontal, Scale.wide).frame(height: Scale.field)
                .foregroundStyle(isMain ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                .background(
                    isMain ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.quaternary),
                    in: RoundedRectangle(cornerRadius: Scale.round))
        }
        .buttonStyle(Bare()).focusable(false).lit()
    }
}

/// Your answer to an invitation, the one given lit.
struct ReplySwitch: View {
    /// An answer on its way, until which no other is given.
    enum Pending: Equatable {
        case none, another
        case thisOne(Core.EventReply)

        var isOfThisOne: Bool { if case .thisOne = self { true } else { false } }

        static func of(_ answering: MissionControlModel.Answering?, to its: [Core.Target]) -> Pending {
            guard let answering else { return .none }
            return its.contains(answering.to) ? .thisOne(answering.reply) : .another
        }
    }

    let reply: Core.EventReply
    let pending: Pending
    let act: (MissionControlView.Act) -> Void

    private static let answers: [(reply: Core.EventReply, words: String)] = [
        (.going, "Going"), (.maybe, "Maybe"), (.notGoing, "Not Going"),
    ]

    var body: some View {
        HStack(spacing: Scale.lead) {
            ForEach(Self.answers, id: \.reply) { answer in
                let isGiven = pending.isOfThisOne ? pending == .thisOne(answer.reply) : answer.reply == reply
                Button { if !isGiven { act(.reply(answer.reply)) } } label: {
                    Text(answer.words).fontWeight(.medium).frame(maxWidth: .infinity, minHeight: Scale.row)
                        .foregroundStyle(isGiven ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                        .background(isGiven ? Color.accentColor : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
                }
                .buttonStyle(Bare()).focusable(false).lit().pointed(isGiven ? .arrow : .pointingHand)
                .accessibilityAddTraits(isGiven ? .isSelected : [])
            }
        }
        .padding(Scale.track).background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
        .disabled(pending != .none).opacity(pending == .none ? 1 : 0.6)
    }
}

private struct AttendeeRow: View {
    let attendee: Core.Attendee

    private var mark: (sign: String, color: NSColor) {
        switch attendee.reply {
        case .going, .yours: ("✓", .systemGreen)
        case .notGoing: ("✕", .systemRed)
        case .maybe, .notAnswered: ("?", .systemOrange)
        }
    }

    var body: some View {
        HStack(spacing: Scale.space) {
            PersonRow(name: attendee.name, isYou: attendee.isYou, organizes: attendee.organizes)
            Text(mark.sign).fontWeight(.bold).foregroundStyle(Color(nsColor: mark.color))
                .accessibilityLabel(attendee.reply.words)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct PersonRow: View {
    let name: String
    var isYou = false
    let organizes: Bool

    var body: some View {
        let colors: [NSColor] = [.systemPurple, .systemBrown, .systemPink, .systemGreen, .systemBlue, .systemTeal]
        let color = colors[name.unicodeScalars.reduce(0) { $0 + Int($1.value) } % colors.count]
        HStack(spacing: Scale.space) {
            Text(name.prefix(1).uppercased()).font(.system(size: Scale.small, weight: .bold)).foregroundStyle(.white)
                .frame(width: Scale.button, height: Scale.button).background(Color(nsColor: color), in: Circle())
                .accessibilityHidden(true)
            Text(isYou ? "You" : name).lineLimit(1)
            if organizes { Text("Organizer").font(.system(size: Scale.small)).foregroundStyle(.secondary) }
            Spacer(minLength: Scale.space)
        }
        .frame(height: Scale.field).accessibilityElement(children: .combine)
    }
}

private struct WorkRow: View {
    let work: Core.EventWork

    private var color: Color {
        switch work.state {
        case .passed: Color(nsColor: .systemGreen)
        case .working, .needsYou: Color(nsColor: .systemOrange)
        case .landing, .failed, .idle: work.state.color
        }
    }

    var body: some View {
        HStack(spacing: Scale.space) {
            Text(work.state == .passed ? "✓" : "●").font(.system(size: Scale.small, weight: .bold)).foregroundStyle(color)
                .frame(width: 12).accessibilityHidden(true)
            Text([work.id, work.title].compactMap { $0 }.joined(separator: " ")).lineLimit(1)
            Spacer(minLength: Scale.space)
            Text(work.stands).foregroundStyle(.secondary).lineLimit(1)
        }
        .font(.system(size: Scale.plain)).frame(height: Scale.row).accessibilityElement(children: .combine)
    }
}

/// The next working day's first events.
private struct NextDayRows: View {
    let next: Core.NextDay
    let day: Core.CalendarDay?
    let clock: DayClock

    var body: some View {
        let events = (day?.events ?? []).filter { !$0.allDay }.prefix(3)
        Heading(
            title: "Next: \(clock.weekday(next.date))", right: next.passesWeekend ? "Nothing this weekend" : "")
        if events.isEmpty { Text("Nothing on it").font(.system(size: Scale.plain)).foregroundStyle(.secondary) }
        ForEach(events, id: \.item) { event in
            HStack(spacing: Scale.space) {
                Text(event.starts.map(clock.time) ?? "").foregroundStyle(.secondary).monospacedDigit()
                    .frame(width: 66, alignment: .leading)
                Text(event.title).lineLimit(1)
            }
            .font(.system(size: Scale.plain)).frame(height: Scale.row).accessibilityElement(children: .combine)
        }
    }
}
