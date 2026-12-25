import SwiftUI
import SwitchboardKit

/// Mission control's Slack (board 264), in Slack's own three columns: the
/// sections, the threads of the chosen one, and the chosen thread with what
/// its messages name of your work and a reply box.
struct SlackView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let reply: Core.Reply?
    let pictures: [Core.PictureId: CGImage]
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        let chosen = listing.chosen
        GeometryReader { room in
            // A narrow window leaves the thread its part.
            let width = min(control.widths.list(MissionControl.slack), max(200, Double(room.size.width) - 428))
            columns(chosen, width: width)
        }
    }

    private func columns(_ chosen: MissionControl.Row?, width: Double) -> some View {
        let hasThread = chosen?.beside != nil
        return HStack(spacing: 0) {
            SlackSections(
                sections: listing.sections, chosen: chosen?.slack?.section.id, hasKeys: control.focus == .sections,
                pictures: pictures, act: act
            )
            .frame(width: 188)
            Divider()
            SlackRows(control: control, listing: listing, pictures: pictures, act: act)
                .frame(minWidth: hasThread ? width : nil, maxWidth: hasThread ? width : .infinity)
            if hasThread { Edge(width: width) { act(.list($0)) } }
            if let chosen, hasThread {
                SlackThreadPane(control: control, row: chosen, reply: reply, pictures: pictures, act: act).id(chosen.id)
            }
        }
    }
}

private struct NewChip: View {
    let words: String
    let isLit: Bool
    /// Blue words on it, rather than white ones on blue, while it isn't lit.
    var isTold = false

    var body: some View {
        Text(words).font(.system(size: 11, weight: .semibold)).monospacedDigit()
            .foregroundStyle(isLit ? AnyShapeStyle(.white) : isTold ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.secondary))
            .padding(.horizontal, 6).frame(minWidth: 18, minHeight: 17)
            .background(
                isLit ? AnyShapeStyle(Color.accentColor) : isTold
                    ? AnyShapeStyle(Color.accentColor.opacity(0.18)) : AnyShapeStyle(.quaternary), in: Capsule())
    }
}

private struct SlackSections: View {
    let sections: [MissionControl.Section]
    let chosen: String?
    let hasKeys: Bool
    let pictures: [Core.PictureId: CGImage]
    let act: (MissionControlView.Act) -> Void

    private struct Named: Identifiable {
        let id: String
        let of: Core.SlackSection
        let new: Int
    }

    private var named: [Named] {
        sections.compactMap { section in
            guard let of = section.rows.first?.slack?.section else { return nil }
            return Named(id: of.id, of: of, new: section.rows.reduce(0) { $0 + ($1.slack?.new ?? 0) })
        }
    }

    var body: some View {
        let all = named
        GeometryReader { room in
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 1) {
                        ForEach(all.filter { ![.channel, .direct].contains($0.of.kind) }) { row($0) }
                        heading("Channels", all.filter { $0.of.kind == .channel })
                        heading("Direct Messages", all.filter { $0.of.kind == .direct })
                        Text("Older messages stay in Slack.").font(.system(size: 11)).foregroundStyle(.secondary)
                            .padding(.horizontal, 10).padding(.top, 12)
                    }
                    .padding(.horizontal, 8).padding(.vertical, 10)
                    .frame(width: room.size.width, alignment: .topLeading)
                    .frame(minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(MissionControl.slack)) })
                }
                .onChange(of: chosen, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
            }
        }
    }

    @ViewBuilder private func heading(_ title: String, _ sections: [Named]) -> some View {
        if !sections.isEmpty {
            Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                .padding(.horizontal, 10).frame(height: 26).padding(.top, 8)
            ForEach(sections) { row($0) }
        }
    }

    private func row(_ section: Named) -> some View {
        let isChosen = section.id == chosen
        return HStack(spacing: 8) {
            switch section.of.kind {
            case .mentions: Text("@").foregroundStyle(.secondary)
            case .threads: Image(systemName: "line.3.horizontal").font(.system(size: 11)).foregroundStyle(.secondary)
            case .reminders: Image(systemName: "clock").font(.system(size: 11)).foregroundStyle(.secondary)
            case .direct:
                Face(name: section.of.title, size: 16, photo: section.of.person?.photo.flatMap { pictures[$0] })
            case .channel: EmptyView()
            }
            Text(section.of.name).fontWeight(section.new > 0 ? .bold : .regular).lineLimit(1)
            Spacer(minLength: 6)
            if section.new > 0 {
                NewChip(words: "\(section.new)", isLit: isChosen).accessibilityLabel("\(section.new) new")
            }
        }
        .padding(.horizontal, 10).frame(height: 27)
        .background(isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 7))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: 7))
        .modifier(
            ItemMouse(
                id: section.id, isChosen: isChosen, press: { act(.slackSection(section.id)) },
                menu: { act(.sectionMenu(section.id)) }))
    }
}

/// The chosen section's threads, the oldest first.
private struct SlackRows: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let pictures: [Core.PictureId: CGImage]
    let act: (MissionControlView.Act) -> Void

    private static let row = 74.0

    var body: some View {
        let chosen = listing.chosen
        let section = listing.sections.first { $0.rows.contains { $0.id == chosen?.id } }
        VStack(alignment: .leading, spacing: 0) {
            if let says = control.says(MissionControl.slack) {
                Text(says.withMacKeys).font(.system(size: 12)).foregroundStyle(.secondary).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true).padding(.horizontal, 20).padding(.top, 12)
            }
            if let section {
                HStack(alignment: .firstTextBaseline) {
                    Text(section.title).font(.system(size: 15, weight: .bold)).lineLimit(1)
                    Spacer(minLength: 8)
                    Text("Oldest first").font(.system(size: 11)).foregroundStyle(.secondary)
                }
                .padding(.horizontal, 20).padding(.top, 12).padding(.bottom, 8)
                list(section, chosen: chosen?.id)
            } else {
                Text("Nothing matches").foregroundStyle(.secondary).padding(20)
                Spacer(minLength: 0)
            }
        }
        .frame(maxHeight: .infinity, alignment: .topLeading)
    }

    private func list(_ section: MissionControl.Section, chosen: String?) -> some View {
        GeometryReader { room in
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(section.rows) { row in
                            if let slack = row.slack {
                                let isChosen = row.id == chosen
                                SlackThreadRow(
                                    row: row, slack: slack, isChosen: isChosen,
                                    hasKeys: isChosen && control.focus == .list, pictures: pictures
                                )
                                .modifier(
                                    ItemMouse(
                                        id: row.id, isChosen: isChosen,
                                        press: { act(.press(row: row.id, in: MissionControl.slack)) },
                                        menu: { act(.rowMenu(row: row.id, in: MissionControl.slack)) }))
                            }
                        }
                    }
                    .padding(.horizontal, 10).padding(.bottom, 10)
                    .frame(width: room.size.width, alignment: .topLeading)
                    .frame(minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(MissionControl.slack)) })
                }
                .onChange(of: chosen, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
            }
            .onChange(of: max(1, Int(room.size.height / Self.row)), initial: true) { _, now in act(.rows(now)) }
        }
    }
}

private struct SlackThreadRow: View {
    let row: MissionControl.Row
    let slack: Core.SlackRow
    let isChosen: Bool
    let hasKeys: Bool
    let pictures: [Core.PictureId: CGImage]

    private static let mostFaces = 5

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Face(name: slack.by.name, size: 32, photo: slack.by.photo.flatMap { pictures[$0] })
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(slack.by.name).fontWeight(.semibold).lineLimit(1)
                    Text(slack.facts().joined(separator: " · ")).font(.system(size: 11)).foregroundStyle(.secondary)
                        .lineLimit(1)
                    Spacer(minLength: 6)
                    Text(row.time.map { Core.age($0) } ?? "").font(.system(size: 11)).foregroundStyle(.secondary)
                        .monospacedDigit().fixedSize()
                }
                Text(SlackWords.marked(slack.text)).lineLimit(2).multilineTextAlignment(.leading)
                if slack.replies > 0 || slack.new > 0 { replies.padding(.top, 4) }
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .opacity(slack.mine ? 0.6 : 1)
        .background(isChosen ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(Color.accentColor.opacity(hasKeys ? 1 : isChosen ? 0.45 : 0), lineWidth: hasKeys ? 2.5 : 1.5)
        }
    }

    private var replies: some View {
        HStack(spacing: 4) {
            if slack.replies > 0 {
                ForEach(Array(slack.people.prefix(Self.mostFaces).enumerated()), id: \.offset) { _, person in
                    Face(name: person.name, size: 16, photo: person.photo.flatMap { pictures[$0] })
                }
                Text(slack.repliesLine).font(.system(size: 11, weight: .semibold)).foregroundStyle(Color.accentColor)
                    .padding(.leading, 3)
            }
            if slack.new > 0 { NewChip(words: "\(slack.new) new", isLit: false, isTold: true) }
            if slack.answered, slack.replies > 0 {
                Text("↩ replied").font(.system(size: 11)).foregroundStyle(.secondary)
            }
        }
    }
}

/// A message's words, whoever it names lit.
private enum SlackWords {
    static func marked(_ text: String) -> AttributedString {
        var marked = AttributedString()
        // Each word with what follows it, so nothing between them is lost.
        var word = ""
        func add() {
            var piece = AttributedString(word)
            if word.count > 1, word.hasPrefix("@") {
                piece.foregroundColor = .accentColor
                if word.lowercased().hasPrefix("@you") {
                    piece.foregroundColor = .primary
                    piece.backgroundColor = .accentColor.opacity(0.28)
                }
            }
            marked += piece
            word = ""
        }
        for char in text {
            if char.isWhitespace {
                add()
                marked += AttributedString(String(char))
            } else {
                word.append(char)
            }
        }
        add()
        return marked
    }
}

/// The chosen thread, whole, and the box a reply to it is written from.
private struct SlackThreadPane: View {
    let control: MissionControl
    let row: MissionControl.Row
    let reply: Core.Reply?
    let pictures: [Core.PictureId: CGImage]
    let act: (MissionControlView.Act) -> Void

    private var thread: Core.SlackThread? { if case .slackThread(let thread) = reply { thread } else { nil } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(title).font(.system(size: 15, weight: .bold))
                Text(thread?.line ?? "").font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
            }
            .padding(.horizontal, 18).padding(.top, 12).padding(.bottom, 10)
            Divider()
            messages.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            if let offer = control.slackReply { box(offer) }
        }
        .modifier(Ring(isOn: control.focus == .beside, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
        .onRightClick { act(.rowMenu(row: row.id, in: MissionControl.slack)) }
    }

    private var title: String {
        if row.slack?.section.kind == .reminders { return "Reminder" }
        return (thread?.replies ?? row.slack?.replies ?? 0) > 0 ? "Thread" : "Message"
    }

    @ViewBuilder private var messages: some View {
        if let thread {
            GeometryReader { room in
                ScrolledText(
                    top: control.beside.top, last: control.beside.last, moved: { act(.scroll($0)) },
                    fits: { act(.fits(last: $0, rows: $1)) }
                ) {
                    SlackMessages(
                        thread: thread, markFailed: row.slack?.markFailed, tabs: control.parts.tabs, pictures: pictures
                    ) { act(.play(file: $0)) }
                        .padding(.horizontal, 18).padding(.vertical, 14)
                        .frame(width: room.size.width, alignment: .topLeading)
                }
            }
        } else if case .refused(let why) = reply {
            Text(why).foregroundStyle(.secondary).textSelection(.enabled).padding(18)
        } else {
            Text("Loading…").foregroundStyle(.secondary).padding(18)
        }
    }

    /// Opens the box the reply is written in, over the thread.
    private func box(_ offer: Core.Offer) -> some View {
        Button { act(.slackReply) } label: {
            VStack(alignment: .leading, spacing: 8) {
                Text(offer.words).foregroundStyle(.tertiary)
                HStack {
                    Text("As you, in \(row.slack?.section.kind == .direct ? row.slack?.section.name ?? "" : place)")
                        .foregroundStyle(.secondary).lineLimit(1)
                    Spacer(minLength: 8)
                    HStack(spacing: 6) {
                        Text("Write…").fontWeight(.medium)
                        Text(control.focus == .reply ? "↩" : "⇥").opacity(0.7)
                    }
                    .foregroundStyle(.white).padding(.horizontal, 12).frame(height: 24)
                    .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 6))
                }
                .font(.system(size: 12))
            }
            .padding(.horizontal, 12).padding(.vertical, 9)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
            .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
            .modifier(Ring(isOn: control.focus == .reply, radius: 10))
        }
        .buttonStyle(Bare()).focusable(false).lit()
        .padding(.horizontal, 18).padding(.bottom, 16).padding(.top, 8)
    }

    private var place: String { thread?.line.components(separatedBy: " · ").first ?? row.slack?.section.name ?? "" }
}

/// A thread's messages and what they name of your work.
struct SlackMessages: View {
    let thread: Core.SlackThread
    /// Why it couldn't be marked read in Slack.
    let markFailed: String?
    let tabs: [Core.TabId: Core.Tab]
    let pictures: [Core.PictureId: CGImage]
    /// None where its files can't be opened.
    let play: ((String) -> Void)?

    var body: some View {
        // How long ago each was goes on by itself, in a hosting view of its own.
        TimelineView(.everyMinute) { _ in
            VStack(alignment: .leading, spacing: 13) {
                let firstNew = thread.firstNew
                ForEach(Array(thread.messages.enumerated()), id: \.offset) { at, message in
                    if at == firstNew { divider }
                    show(message)
                }
                if thread.reading { Text("Reading the thread…").foregroundStyle(.secondary) }
                if let failed = thread.failed { wrong("Couldn't read \(thread.kept ? "it again" : "the thread"): \(failed)") }
                if let markFailed { wrong("Couldn't mark it read in Slack: \(markFailed)") }
                SlackWork(tickets: thread.tickets, events: thread.events, tabs: tabs)
            }
            .frame(maxWidth: .infinity, alignment: .topLeading)
        }
        .font(.system(size: 13))
    }

    private func wrong(_ words: String) -> some View {
        Text(words).foregroundStyle(Core.ItemState.failed.color).textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var divider: some View {
        HStack(spacing: 8) {
            Text("New").font(.system(size: 11, weight: .semibold))
            Rectangle().frame(height: 1).opacity(0.5)
        }
        .foregroundStyle(Core.ItemState.failed.color)
    }

    private func show(_ message: Core.SlackMessage) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Face(name: message.by.name, size: 32, photo: message.by.photo.flatMap { pictures[$0] })
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(message.by.name).fontWeight(.semibold)
                    Text(Core.age(message.at)).font(.system(size: 11)).foregroundStyle(.secondary)
                }
                if !message.text.isEmpty {
                    Text(SlackWords.marked(message.text)).lineSpacing(3).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                ForEach(Array(message.files.enumerated()), id: \.offset) { _, file in show(file) }
                if !message.reactions.isEmpty { show(message.reactions) }
            }
        }
    }

    private func show(_ reactions: [Core.SlackReactions]) -> some View {
        HStack(spacing: 5) {
            ForEach(reactions, id: \.emoji) { one in
                Text("\(one.emoji) \(one.count)").font(.system(size: 11)).monospacedDigit()
                    .padding(.horizontal, 7).frame(height: 20)
                    .background(
                        one.mine ? AnyShapeStyle(Color.accentColor.opacity(0.28)) : AnyShapeStyle(.quaternary), in: Capsule())
            }
        }
        .padding(.top, 4)
    }

    private func show(_ file: Core.SlackFile) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            if let id = file.picture, let picture = pictures[id] {
                Button { play?(file.id) } label: {
                    Image(decorative: picture, scale: 1).resizable().scaledToFit()
                        .frame(maxWidth: 250, maxHeight: 190, alignment: .leading)
                        .clipShape(RoundedRectangle(cornerRadius: 9))
                        .overlay(alignment: .bottomTrailing) { if file.isVideo { playMark } }
                }
                .buttonStyle(Bare()).focusable(false).lit().disabled(play == nil)
                .accessibilityLabel("\(file.isVideo ? "Play" : "Show") \(file.name)")
            } else if file.kept, let play {
                Button { play(file.id) } label: {
                    Label(file.isVideo ? "Play" : "Show", systemImage: file.isVideo ? "play.fill" : "photo")
                        .font(.system(size: 12)).padding(.horizontal, 10).frame(height: 24)
                        .background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
                }
                .buttonStyle(Bare()).focusable(false).lit()
            }
            Text(file.failed.map { "\(file.name) · couldn't read it: \($0)" } ?? file.name)
                .font(.system(size: 11)).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
        .padding(.top, 6)
    }

    private var playMark: some View {
        Image(systemName: "play.fill").font(.system(size: 12)).foregroundStyle(.white)
            .frame(width: 32, height: 32).background(.black.opacity(0.55), in: Circle()).padding(12)
    }
}

/// The tickets and events of yours some words name.
struct SlackWork: View {
    let tickets: [Core.SlackTicket]
    let events: [Core.SlackEvent]
    let tabs: [Core.TabId: Core.Tab]

    @ViewBuilder var body: some View {
        let events = self.events.filter { !$0.isOver() }
        if !tickets.isEmpty || !events.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("From Your Work").font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                ForEach(Array(tickets.enumerated()), id: \.offset) { _, ticket in
                    let tab = ticket.tab.map { tab in tabs[tab].map { "Tab \($0.number)" } ?? "In a tab" }
                    line(
                        "circle", "\(ticket.name) \(ticket.title)",
                        [ticket.state, tab ?? "No tab yet"].filter { !$0.isEmpty }.joined(separator: " · "))
                }
                ForEach(Array(events.enumerated()), id: \.offset) { _, event in
                    line("calendar", event.title, event.soon())
                }
            }
            .padding(.top, 4)
        }
    }

    private func line(_ symbol: String, _ words: String, _ right: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: symbol).font(.system(size: 11)).foregroundStyle(.secondary)
            Text(words).lineLimit(1)
            Spacer(minLength: 8)
            Text(right).foregroundStyle(.secondary).fixedSize()
        }
        .accessibilityElement(children: .combine)
    }
}
