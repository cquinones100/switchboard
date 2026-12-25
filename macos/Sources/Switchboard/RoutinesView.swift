import SwiftUI
import SwitchboardKit

/// Mission control's Routines (board 256): a table with a row a routine and a
/// switch that pauses it, the week's runs under it, and the chosen one beside.
struct RoutinesView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void

    private static let row = 30.0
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
            let columns = Columns(room.size.width - 24)
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if table.sections.isEmpty {
                            Text("Nothing matches").foregroundStyle(.secondary).padding(10)
                        } else {
                            columns.line(
                                Text("Name"), Text("Schedule"), Text("Last Run"), Text("Next Run"), Text("On")
                            )
                            .font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary).frame(height: 26)
                            Divider()
                            ForEach(table.sections, id: \.title) { section in
                                Text(section.title).font(.system(size: 11, weight: .semibold))
                                    .foregroundStyle(.secondary)
                                    .padding(.horizontal, 10).padding(.bottom, 4)
                                    .frame(height: 34, alignment: .bottomLeading)
                                ForEach(Array(section.rows.enumerated()), id: \.element.id) { at, row in
                                    line(row, isStriped: at % 2 == 1, in: columns)
                                }
                            }
                            WeekView(week: table.week).padding(.top, 26).id(Self.week)
                        }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .frame(minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(MissionControl.routines)) })
                }
                .onChange(of: listing.chosen?.id, initial: true) { _, now in
                    guard let now else { return }
                    // The week is reached by moving down to the last routine.
                    if now == last { scroll.scrollTo(Self.week, anchor: .bottom) } else { scroll.scrollTo(now) }
                }
            }
            .onChange(of: max(1, Int(room.size.height / Self.row)), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private func line(_ row: RoutinesTable.Row, isStriped: Bool, in columns: Columns) -> some View {
        let isChosen = listing.chosen?.id == row.id
        let fill: AnyShapeStyle =
            isChosen ? AnyShapeStyle(.quaternary) : isStriped ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear)
        return columns.line(
            HStack(spacing: 8) {
                MarkView(mark: row.mark).frame(width: 14)
                Text(row.name).fontWeight(.medium).foregroundStyle(row.isOn ? .primary : .secondary)
            },
            Text(row.schedule).foregroundStyle(.secondary),
            HStack(spacing: 5) {
                if let last = row.last { OutcomeMark(outcome: last) }
                Text(row.lastWords).foregroundStyle(row.last == nil ? .secondary : .primary)
            },
            Text(row.next).foregroundStyle(.secondary),
            Toggle("On", isOn: Binding { row.isOn } set: { _ in act(.take(["pause", "resume"], routine: row.id)) })
                .labelsHidden().toggleStyle(.switch).controlSize(.mini).tint(.green).focusable(false)
        )
        .font(.system(size: 12.5)).monospacedDigit().frame(height: Self.row)
        .background(fill, in: RoundedRectangle(cornerRadius: 7))
        .modifier(Ring(isOn: isChosen, radius: 7))
        .modifier(
            ItemMouse(
                id: row.id, isChosen: isChosen,
                press: { act(.press(row: row.id, in: MissionControl.routines)) },
                menu: { act(.rowMenu(row: row.id, in: MissionControl.routines)) }))
    }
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
        content.lineLimit(1).padding(.horizontal, 10).frame(width: width * share, alignment: side)
    }
}

private struct MarkView: View {
    let mark: RoutinesTable.Mark

    var body: some View {
        if mark == .running {
            ProgressView().controlSize(.mini)
        } else {
            Image(systemName: symbol).font(.system(size: 10, weight: .bold))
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
        Image(systemName: symbol).font(.system(size: 10, weight: .bold)).foregroundStyle(color)
            .accessibilityLabel(words)
    }
}

private struct WeekView: View {
    let week: RoutinesTable.Week

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HeadLine(title: "This Week", right: week.range).padding(.horizontal, 10)
            Grid(horizontalSpacing: 0, verticalSpacing: 0) {
                GridRow {
                    Text("")
                    ForEach(week.days, id: \.title) { day in
                        Text(day.title).foregroundStyle(day.isToday ? Core.ItemState.failed.color : .secondary)
                            .frame(maxWidth: .infinity)
                    }
                }
                .font(.system(size: 11, weight: .medium)).frame(height: 26)
                Divider()
                ForEach(week.rows) { row in
                    GridRow {
                        Text(row.name).lineLimit(1).frame(width: 150, alignment: .leading)
                        ForEach(Array(week.days.enumerated()), id: \.offset) { at, day in
                            runs(of: row, at, day).frame(maxWidth: .infinity)
                        }
                    }
                    .frame(height: 30)
                }
            }
            .font(.system(size: 12.5)).monospacedDigit().padding(.horizontal, 14).padding(.vertical, 5)
            .modifier(Boxed())
            legend.font(.system(size: 11)).foregroundStyle(.secondary).padding(.horizontal, 10).padding(.top, 3)
        }
    }

    @ViewBuilder private func runs(of row: RoutinesTable.Week.Row, _ at: Int, _ day: RoutinesTable.Day) -> some View {
        let runs = row.days.indices.contains(at) ? row.days[at] : []
        HStack(spacing: 4) {
            ForEach(runs, id: \.outcome) { run in
                if run.count > 1 { Text("\(run.count)") }
                OutcomeMark(outcome: run.outcome)
            }
            if runs.isEmpty, day.isToday, row.isPaused { MarkView(mark: .paused) }
        }
        .accessibilityElement(children: .combine)
    }

    private var legend: some View {
        HStack(spacing: 14) {
            if week.has(.late) { key(OutcomeMark(outcome: .late), "Ran late, on waking") }
            if week.has(.skipped) { key(OutcomeMark(outcome: .skipped), "Missed, or still running") }
            if week.rows.contains(where: \.isPaused) { key(MarkView(mark: .paused), "Paused") }
        }
    }

    private func key(_ mark: some View, _ words: String) -> some View {
        HStack(spacing: 5) {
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
            Spacer(minLength: 8)
            Text(right).fontWeight(.medium).lineLimit(1)
        }
        .font(.system(size: 11)).foregroundStyle(.secondary)
    }
}

struct Boxed: ViewModifier {
    func body(content: Content) -> some View {
        content.frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
            .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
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
                whole.padding(.horizontal, 20).padding(.vertical, 18)
                    .frame(width: room.size.width, alignment: .topLeading)
                    // A hosting view of its own, which takes none of it.
                    .environment(\.look, look).font(.system(size: 13))
            }
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var whole: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(detail.name).font(.system(size: 19, weight: .bold)).textSelection(.enabled)
            Text(detail.about).foregroundStyle(.secondary).padding(.top, 4)
            if let offer {
                Button { take(offer) } label: {
                    Text(offer.words).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                        .foregroundStyle(.white).padding(.horizontal, 12).frame(height: 28)
                        .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 7))
                }
                .buttonStyle(Bare()).focusable(false).lit().padding(.top, 14)
            }
            part("Prompt") {
                Text(detail.prompt).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14).padding(.vertical, 11).modifier(Boxed())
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
                    HStack(spacing: 7) {
                        OutcomeMark(outcome: run.outcome).frame(width: 12)
                        Text(run.words).lineLimit(1).help(run.words)
                        Spacer(minLength: 8)
                        Text(run.took).foregroundStyle(.secondary).fixedSize()
                    }
                    .font(.system(size: 12)).monospacedDigit().frame(height: 24)
                }
            }
        }
    }

    private func part(_ title: String, _ right: String = "", @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HeadLine(title: title, right: right).padding(.bottom, 6)
            content()
        }
        .padding(.top, 16)
    }

    private func said(_ output: RoutineDetail.Output) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            if let text = output.text { Text(text) }
            if let failed = output.failed {
                Text("✕ failed: \(failed)").foregroundStyle(Core.ItemState.failed.color)
            }
            if output.text == nil, output.failed == nil { Text("No reply was kept.").foregroundStyle(.secondary) }
        }
        .font(.system(size: 11.5, design: .monospaced)).textSelection(.enabled)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 14).padding(.vertical, 11).modifier(Boxed())
    }
}

private struct Chip: View {
    let words: String

    var body: some View {
        Text(words).font(.system(size: 11, weight: .semibold)).lineLimit(1).truncationMode(.middle)
            .padding(.horizontal, 8).frame(height: 20).background(.quaternary, in: Capsule()).help(words)
    }
}

/// Its views one after another, on as many lines as they take.
struct Flow: Layout {
    var gap = 6.0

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
