import SwiftUI
import SwitchboardKit

/// Mission control's Routines (board 256): a table with a row a routine and a
/// switch that pauses it, the week's runs under it, and the chosen one beside.
struct RoutinesView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void

    private static let week = "this week"

    var body: some View {
        GeometryReader { room in
            HStack(spacing: 0) {
                list
                if let row = listing.chosen, let detail = RoutineDetail(row) {
                    // Never more than the list keeps.
                    let width = min(control.besideWidth, room.size.width / 2)
                    Edge(width: width, isAtRight: true) { act(.list($0)) }
                    RoutinePane(
                        detail: detail, offer: control.offer(["allow-needed", "run-now"], of: row.id),
                        scroll: control.beside, hasKeys: control.focus == .beside, act: act
                    ) { offer in
                        let acts = offer.choices["act"]?.map(\.value) ?? []
                        act(.take(acts, routine: row.id))
                    }
                    .frame(width: width).id(row.id)
                }
            }
            .onChange(of: room.size.width / 2, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    private var list: some View {
        let table = RoutinesTable(listing)
        let last = table.sections.last?.rows.last?.id
        return GeometryReader { room in
            let columns = Columns(room.size.width - 2 * Scale.pad)
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if table.sections.isEmpty {
                            Text("Nothing matches").foregroundStyle(.secondary).padding(Scale.pad)
                        } else {
                            columns.line(
                                Text("Name"), Text("Schedule"), Text("Last Run"), Text("Next Run"), Text("On")
                            )
                            .font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.secondary).frame(height: Scale.row)
                            Divider()
                            ForEach(table.sections, id: \.title) { section in
                                Text(section.title).font(.system(size: Scale.small, weight: .semibold))
                                    .foregroundStyle(.secondary)
                                    .padding(.horizontal, Scale.pad).padding(.bottom, Scale.lead)
                                    .frame(height: Scale.head + Scale.space, alignment: .bottomLeading)
                                ForEach(Array(section.rows.enumerated()), id: \.element.id) { at, row in
                                    line(row, isStriped: at % 2 == 1, in: columns)
                                }
                            }
                            WeekView(week: table.week).padding(.top, Scale.wide).id(Self.week)
                        }
                    }
                    .padding(.horizontal, Scale.pad).padding(.vertical, Scale.space)
                    .frame(minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(MissionControl.routines)) })
                }
                .onChange(of: listing.chosen?.id, initial: true) { _, now in
                    guard let now else { return }
                    // The week is reached by moving down to the last routine.
                    if now == last { scroll.scrollTo(Self.week, anchor: .bottom) } else { scroll.scrollTo(now) }
                }
            }
            .onChange(of: max(1, Int(room.size.height / Scale.row)), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private func line(_ row: RoutinesTable.Row, isStriped: Bool, in columns: Columns) -> some View {
        let isChosen = listing.chosen?.id == row.id
        let fill: AnyShapeStyle =
            isChosen ? AnyShapeStyle(.quaternary) : isStriped ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear)
        return columns.line(
            HStack(spacing: Scale.space) {
                MarkView(mark: row.mark).frame(width: Scale.pill)
                Text(row.name).fontWeight(.medium).foregroundStyle(row.isOn ? .primary : .secondary)
            },
            Text(row.schedule).foregroundStyle(.secondary),
            HStack(spacing: Scale.space) {
                if let last = row.last { OutcomeMark(outcome: last) }
                Text(row.lastWords).foregroundStyle(row.last == nil ? .secondary : .primary)
            },
            Text(row.next).foregroundStyle(.secondary),
            Toggle("On", isOn: Binding { row.isOn } set: { _ in flip(row) })
                .labelsHidden().toggleStyle(.switch).controlSize(.mini).tint(.green).focusable(false)
                // A click on it or just past it is the frame's, not the row's.
                .allowsHitTesting(false).frame(height: Scale.button).onClick { flip(row) }
        )
        .font(.system(size: Scale.text)).monospacedDigit().frame(height: Scale.row)
        .background(fill, in: RoundedRectangle(cornerRadius: Scale.round))
        .modifier(Ring(isOn: isChosen, radius: Scale.round))
        .modifier(
            ItemMouse(
                id: row.id, isChosen: isChosen,
                press: { act(.press(row: row.id, in: MissionControl.routines)) },
                menu: { act(.rowMenu(row: row.id, in: MissionControl.routines)) }))
    }

    private func flip(_ row: RoutinesTable.Row) { act(.take(["pause", "resume"], routine: row.id)) }
}

/// The table's columns, each a share of its width.
private struct Columns {
    private let width: Double

    init(_ width: Double) { self.width = max(0, width) }

    func line(
        _ name: some View, _ schedule: some View, _ last: some View, _ next: some View, _ on: some View
    ) -> some View {
        HStack(spacing: 0) {
            cell(name, 0.25)
            cell(schedule, 0.26)
            cell(last, 0.24)
            cell(next, 0.17)
            cell(on, 0.08, .trailing)
        }
    }

    private func cell(_ content: some View, _ share: Double, _ side: Alignment = .leading) -> some View {
        content.lineLimit(1).padding(.horizontal, Scale.pad).frame(width: width * share, alignment: side)
    }
}

private struct MarkView: View {
    let mark: RoutinesTable.Mark

    var body: some View {
        if mark == .running {
            ProgressView().controlSize(.mini)
        } else {
            Image(systemName: symbol).font(.system(size: Scale.small, weight: .bold))
                .foregroundStyle(mark == .failed ? Core.ItemState.failed.color : .secondary)
        }
    }

    private var symbol: String {
        switch mark {
        case .repeats: "arrow.clockwise"
        case .once: "clock"
        case .ranOnce: "checkmark"
        case .paused: "pause.fill"
        case .failed: "exclamationmark"
        case .waiting, .running: "hourglass"
        }
    }
}

private struct OutcomeMark: View {
    let outcome: Core.RoutineOutcome

    var body: some View {
        let (symbol, words, color): (String, String, Color) =
            switch outcome {
            case .ran: ("checkmark", "Ran", Core.ItemState.passed.color)
            case .late: ("checkmark", "Ran late", Core.ItemState.needsYou.color)
            case .skipped: ("minus", "Skipped", .secondary)
            case .failed: ("xmark", "Failed", Core.ItemState.failed.color)
            }
        Image(systemName: symbol).font(.system(size: Scale.small, weight: .bold)).foregroundStyle(color)
            .accessibilityLabel(words)
    }
}

private struct WeekView: View {
    let week: RoutinesTable.Week

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.space) {
            HeadLine(title: "This Week", right: week.range).padding(.horizontal, Scale.pad)
            Grid(horizontalSpacing: 0, verticalSpacing: 0) {
                GridRow {
                    Text("")
                    ForEach(week.days, id: \.title) { day in
                        Text(day.title).foregroundStyle(day.isToday ? Core.ItemState.failed.color : .secondary)
                            .frame(maxWidth: .infinity)
                    }
                }
                .font(.system(size: Scale.small, weight: .medium)).frame(height: Scale.row)
                Divider()
                ForEach(week.rows) { row in
                    GridRow {
                        Text(row.name).lineLimit(1).frame(width: 150, alignment: .leading)
                        ForEach(Array(week.days.enumerated()), id: \.offset) { at, day in
                            runs(of: row, at, day).frame(maxWidth: .infinity)
                        }
                    }
                    .frame(height: Scale.row)
                }
            }
            .font(.system(size: Scale.text)).monospacedDigit().padding(.horizontal, Scale.wide).padding(.vertical, Scale.space)
            .modifier(Boxed())
            legend.font(.system(size: Scale.small)).foregroundStyle(.secondary).padding(.horizontal, Scale.pad).padding(.top, Scale.lead)
        }
    }

    @ViewBuilder private func runs(of row: RoutinesTable.Week.Row, _ at: Int, _ day: RoutinesTable.Day) -> some View {
        let runs = row.days.indices.contains(at) ? row.days[at] : []
        HStack(spacing: Scale.lead) {
            ForEach(runs, id: \.outcome) { run in
                if run.count > 1 { Text("\(run.count)") }
                OutcomeMark(outcome: run.outcome)
            }
            if runs.isEmpty, day.isToday, row.isPaused { MarkView(mark: .paused) }
        }
        .accessibilityElement(children: .combine)
    }

    private var legend: some View {
        HStack(spacing: Scale.wide) {
            if week.has(.late) { key(OutcomeMark(outcome: .late), "Ran late, on waking") }
            if week.has(.skipped) { key(OutcomeMark(outcome: .skipped), "Missed, or still running") }
            if week.rows.contains(where: \.isPaused) { key(MarkView(mark: .paused), "Paused") }
        }
    }

    private func key(_ mark: some View, _ words: String) -> some View {
        HStack(spacing: Scale.space) {
            mark.accessibilityHidden(true)
            Text(words)
        }
    }
}

struct HeadLine: View {
    let title: String
    var right = ""

    var body: some View {
        HStack {
            Text(title).fontWeight(.semibold)
            Spacer(minLength: Scale.space)
            Text(right).fontWeight(.medium).lineLimit(1)
        }
        .font(.system(size: Scale.small)).foregroundStyle(.secondary)
    }
}

struct Boxed: ViewModifier {
    func body(content: Content) -> some View {
        content.frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
            .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
    }
}

/// The chosen routine: its prompt, its tools, what its last run said and its
/// runs.
private struct RoutinePane: View {
    @Environment(\.look) private var look
    let detail: RoutineDetail
    /// What its button does.
    let offer: Core.Offer?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void
    let take: (Core.Offer) -> Void

    var body: some View {
        GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                whole.padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                    .frame(width: room.size.width, alignment: .topLeading)
                    // A hosting view of its own, which takes none of it.
                    .environment(\.look, look).font(.system(size: Scale.text))
            }
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var whole: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(detail.name).font(.system(size: Scale.title, weight: .bold)).textSelection(.enabled)
            Text(detail.about).foregroundStyle(.secondary).padding(.top, Scale.lead)
            if let offer {
                Button { take(offer) } label: {
                    Text(offer.words).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                        .foregroundStyle(.white).padding(.horizontal, Scale.pad).frame(height: Scale.field)
                        .background(Color.accentColor, in: RoundedRectangle(cornerRadius: Scale.round))
                }
                .buttonStyle(Bare()).focusable(false).lit().padding(.top, Scale.wide)
            }
            part("Prompt") {
                Text(detail.prompt).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad).modifier(Boxed())
            }
            part("Allowed Tools") {
                if detail.tools.isEmpty { Text("None").foregroundStyle(.secondary) }
                Flow { ForEach(detail.tools, id: \.self) { Chip(words: $0) } }
            }
            if let output = detail.output {
                part("Last Output", output.line) { said(output) }
            }
            part("Runs", detail.runsThisWeek > 0 ? "\(detail.runsThisWeek) this week" : "") {
                if detail.runs.isEmpty { Text("None yet").foregroundStyle(.secondary) }
                ForEach(Array(detail.runs.enumerated()), id: \.offset) { _, run in
                    HStack(spacing: Scale.space) {
                        OutcomeMark(outcome: run.outcome).frame(width: 12)
                        Text(run.words).lineLimit(1).help(run.words)
                        Spacer(minLength: Scale.space)
                        Text(run.took).foregroundStyle(.secondary).fixedSize()
                    }
                    .font(.system(size: Scale.plain)).monospacedDigit().frame(height: Scale.row)
                }
            }
        }
    }

    private func part(_ title: String, _ right: String = "", @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HeadLine(title: title, right: right).padding(.bottom, Scale.space)
            content()
        }
        .padding(.top, Scale.wide)
    }

    private func said(_ output: RoutineDetail.Output) -> some View {
        VStack(alignment: .leading, spacing: Scale.wide) {
            if let text = output.text { Text(text) }
            if let failed = output.failed {
                Text("✕ failed: \(failed)").foregroundStyle(Core.ItemState.failed.color)
            }
            if output.text == nil, output.failed == nil { Text("No reply was kept.").foregroundStyle(.secondary) }
        }
        .font(.system(size: Scale.small, design: .monospaced)).textSelection(.enabled)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad).modifier(Boxed())
    }
}

private struct Chip: View {
    let words: String

    var body: some View {
        Text(words).font(.system(size: Scale.small, weight: .semibold)).lineLimit(1).truncationMode(.middle)
            .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(.quaternary, in: Capsule()).help(words)
    }
}

/// Its views one after another, on as many lines as they take.
struct Flow: Layout {
    var gap = Scale.space

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let frames = frames(of: subviews, in: width)
        return CGSize(width: frames.map(\.maxX).max() ?? 0, height: frames.map(\.maxY).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, frame) in zip(subviews, frames(of: subviews, in: bounds.width)) {
            view.place(
                at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
                proposal: ProposedViewSize(frame.size))
        }
    }

    private func frames(of subviews: Subviews, in width: Double) -> [CGRect] {
        var (x, y) = (0.0, 0.0)
        return subviews.map { view in
            var size = view.sizeThatFits(.unspecified)
            size.width = min(size.width, width)
            if x > 0, x + size.width > width { (x, y) = (0, y + size.height + gap) }
            defer { x += size.width + gap }
            return CGRect(origin: CGPoint(x: x, y: y), size: size)
        }
    }
}
