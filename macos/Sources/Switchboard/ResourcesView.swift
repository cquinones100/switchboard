import SwiftUI
import SwitchboardKit

/// Mission control's Resources (board 266): a table as Activity Monitor's, a
/// row a tab opened to its processes, the computer's totals and the slots for
/// heavy work under it, and the chosen row's details beside.
struct ResourcesView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let reply: Core.Reply?
    let act: (MissionControlView.Act) -> Void


    var body: some View {
        let table = ResourcesTable(listing, in: control.parts)
        GeometryReader { room in
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    list(table)
                    Divider()
                    Totals(table: table, mouse: mouse, isChosen: isChosen)
                }
                if let row = listing.chosen, let detail = ResourceDetail(row, reply, in: control) {
                    // Never more than the table keeps.
                    let width = min(control.besideWidth, room.size.width / 2)
                    Edge(width: width, isAtRight: true) { act(.list($0)) }
                    ResourcePane(
                        detail: detail, scroll: control.beside, hasKeys: control.focus == .beside, act: act
                    )
                    .frame(width: width).id(row.id)
                }
            }
            .onChange(of: room.size.width / 2, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    private func isChosen(_ id: String) -> Bool { listing.chosen?.id == id }

    private func mouse(_ id: String) -> ItemMouse {
        ItemMouse(
            id: id, isChosen: isChosen(id), press: { act(.press(row: id, in: MissionControl.resources)) },
            menu: { act(.rowMenu(row: id, in: MissionControl.resources)) })
    }

    private func list(_ table: ResourcesTable) -> some View {
        // Followed as it is chosen alone: a reading that moves the rows leaves
        // the list where it was scrolled.
        let chosen = table.lines.first { isChosen($0.id) }?.id
        return GeometryReader { room in
            let columns = Columns(width: max(0, room.size.width - 2 * Scale.pad))
            VStack(alignment: .leading, spacing: 0) {
                headings(columns)
                Divider()
                ScrollViewReader { scroll in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            if listing.sections.isEmpty {
                                Text("Nothing matches").foregroundStyle(.secondary).padding(Scale.pad)
                            }
                            ForEach(Array(table.lines.enumerated()), id: \.element.id) { at, one in
                                line(one, isStriped: at % 2 == 1, in: columns)
                            }
                        }
                        .frame(minHeight: max(0, room.size.height - Scale.head - 2 * Scale.space), alignment: .topLeading)
                        .background(RightClick { act(.viewMenu(MissionControl.resources)) })
                    }
                    .onChange(of: chosen, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
                }
            }
            .padding(.horizontal, Scale.pad).padding(.top, Scale.space)
            .onChange(of: max(1, Int((room.size.height - Scale.head - 2 * Scale.space) / Scale.row)), initial: true) { _, now in
                act(.rows(now))
            }
        }
    }

    private func headings(_ columns: Columns) -> some View {
        columns.line { column in
            let isSorted = control.sort.column == column
            HStack(spacing: Scale.lead) {
                Text(column.title).fontWeight(isSorted ? .semibold : .medium)
                if isSorted {
                    Image(systemName: control.sort.isDescending ? "chevron.down" : "chevron.up")
                        .font(.system(size: Scale.glyph, weight: .bold))
                }
            }
            .foregroundStyle(isSorted ? .primary : .secondary).frame(height: Scale.row)
            .contentShape(Rectangle()).lit().onClick { act(.sort(column)) }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(isSorted ? [.isButton, .isSelected] : .isButton)
        }
        .font(.system(size: Scale.small)).frame(height: Scale.row)
    }

    @ViewBuilder private func line(_ one: ResourcesTable.Line, isStriped: Bool, in columns: Columns) -> some View {
        let isLit = isChosen(one.id) && control.focus == .list
        let quiet = isLit ? AnyShapeStyle(.white.opacity(0.75)) : AnyShapeStyle(.secondary)
        let heavy = isLit ? AnyShapeStyle(.white) : AnyShapeStyle(Core.ItemState.failed.color)
        let fill: AnyShapeStyle =
            isLit
            ? AnyShapeStyle(Color.accentColor)
            : isChosen(one.id)
                ? AnyShapeStyle(.quaternary) : isStriped ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear)
        let drawn = columns.line { column in
            switch column {
            case .name: name(one, quiet)
            case .cpu: Text(one.cpu).foregroundStyle(one.isCpuHeavy ? heavy : AnyShapeStyle(.primary))
            case .memory: Text(one.memory).foregroundStyle(one.isMemoryHeavy ? heavy : AnyShapeStyle(.primary))
            case .pid: Text(one.pid).foregroundStyle(quiet)
            case .tab: Text(one.tab.withMacKeys).foregroundStyle(quiet)
            }
        }
        .foregroundStyle(isLit ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .font(.system(size: Scale.text)).monospacedDigit().frame(height: Scale.row)
        .background(fill, in: RoundedRectangle(cornerRadius: Scale.round))
        if one.kind == .rest { drawn } else { drawn.modifier(mouse(one.id)) }
    }

    @ViewBuilder private func name(_ one: ResourcesTable.Line, _ quiet: AnyShapeStyle) -> some View {
        switch one.kind {
        case .tab(let isOpen):
            HStack(spacing: 0) {
                let chevron = Image(systemName: isOpen ? "chevron.down" : "chevron.right")
                    .font(.system(size: Scale.glyph, weight: .bold)).foregroundStyle(quiet)
                    .frame(width: Scale.pill, height: Scale.row, alignment: .leading)
                // Otherwise a click on it is one on its row.
                if control.canFold {
                    chevron.onClick { act(.fold(one.id)) }
                        .accessibilityLabel(isOpen ? "Close" : "Open").accessibilityAddTraits(.isButton)
                } else {
                    chevron.accessibilityHidden(true)
                }
                Text(one.name)
            }
        case .process: Text(one.name).padding(.leading, 2 * Scale.pad).help(one.name)
        case .rest: Text(one.name).foregroundStyle(quiet).padding(.leading, 2 * Scale.pad)
        }
    }
}

/// The table's columns, each a share of its width, the figures never narrower
/// than their widest and the name given what is left.
private struct Columns {
    let width: Double

    private func size(_ column: ResourceSort.Column) -> Double {
        switch column {
        case .name: max(0, width - [.cpu, .memory, .pid, .tab].map(size).reduce(0, +))
        case .cpu: max(76, width * 0.14)
        case .memory: max(80, width * 0.16)
        case .pid: max(78, width * 0.1)
        case .tab: max(64, width * 0.18)
        }
    }

    func line(@ViewBuilder _ cell: @escaping (ResourceSort.Column) -> some View) -> some View {
        HStack(spacing: 0) {
            ForEach(ResourceSort.Column.allCases, id: \.self) { column in
                let isFigure = [.cpu, .memory, .pid].contains(column)
                cell(column).lineLimit(1).padding(.horizontal, Scale.pad)
                    .frame(width: size(column), alignment: isFigure ? .trailing : .leading)
            }
        }
    }
}

/// The last two minutes as a filled line, the newest reading at its right.
private struct ChartView: View {
    let chart: ResourcesTable.Chart

    var body: some View {
        GeometryReader { room in
            let line = Path { path in
                let step = room.size.width / Double(Core.UsageHistory.most - 1)
                let first = Core.UsageHistory.most - chart.points.count
                let points = chart.points.enumerated().map { at, point in
                    CGPoint(x: Double(first + at) * step, y: (1 - point) * (room.size.height - 2) + 1)
                }
                path.addLines(points)
            }
            let area = Path { path in
                guard let box = chart.points.isEmpty ? nil : line.boundingRect else { return }
                path.addPath(line)
                path.addLine(to: CGPoint(x: box.maxX, y: room.size.height))
                path.addLine(to: CGPoint(x: box.minX, y: room.size.height))
                path.closeSubpath()
            }
            let blue = Color(nsColor: .systemBlue)
            area.fill(blue.opacity(0.22))
            line.stroke(blue, style: StrokeStyle(lineWidth: 2, lineJoin: .round))
        }
        .frame(height: Scale.tab).accessibilityHidden(true)
    }
}

/// The whole computer, and who is at the slots for heavy work.
private struct Totals: View {
    let table: ResourcesTable
    let mouse: (String) -> ItemMouse
    let isChosen: (String) -> Bool

    var body: some View {
        HStack(alignment: .top, spacing: Scale.wide) {
            ForEach(table.totals, id: \.title) { total in
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Text(total.title).fontWeight(.semibold)
                        Spacer(minLength: Scale.space)
                        Text(total.words).foregroundStyle(.secondary)
                    }
                    ChartView(chart: total.chart)
                }
                .frame(maxWidth: .infinity)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(table.slots.isEmpty ? "Switchboard" : "Slots").fontWeight(.semibold)
                ViewThatFits(in: .vertical) {
                    lines
                    scrolled
                }
                .frame(maxHeight: 120)
            }
            .frame(maxWidth: .infinity)
        }
        .font(.system(size: Scale.plain)).monospacedDigit().lineLimit(1)
        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad).fixedSize(horizontal: false, vertical: true)
    }

    private var scrolled: some View {
        let chosen = table.slots.flatMap(\.uses).first { isChosen($0.id) }?.id
        return ScrollViewReader { scroll in
            ScrollView { lines }
                .onChange(of: chosen, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
        }
    }

    private var lines: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(table.slots, id: \.name) { kind in
                HStack(spacing: Scale.lead) {
                    Text(kind.name)
                    Spacer(minLength: Scale.space)
                    Text(kind.uses.isEmpty ? kind.held : "\(kind.held) ·").foregroundStyle(.secondary)
                    kind.uses.first.map(use)
                }
                .frame(height: Scale.button)
                ForEach(kind.uses.dropFirst()) { one in
                    use(one).frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            if let own = table.own {
                HStack {
                    Text("Switchboard itself")
                    Spacer(minLength: Scale.space)
                    Text(own).foregroundStyle(.secondary)
                }
                .frame(height: Scale.button)
            }
        }
    }

    private func use(_ one: ResourcesTable.Slots.Use) -> some View {
        Text(one.words.withMacKeys).foregroundStyle(.secondary).padding(.horizontal, Scale.lead)
            .frame(height: Scale.button)
            .background(
                isChosen(one.id) ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
                in: RoundedRectangle(cornerRadius: Scale.round))
            .modifier(Ring(isOn: isChosen(one.id), radius: Scale.round))
            .modifier(mouse(one.id))
    }
}

/// The chosen process, its tab, or the command at a slot.
private struct ResourcePane: View {
    let detail: ResourceDetail
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                whole.font(.system(size: Scale.text)).padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                    .frame(width: room.size.width, alignment: .topLeading)
            }
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var whole: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(detail.title).font(.system(size: Scale.title, weight: .bold)).lineLimit(4).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text(detail.about).foregroundStyle(.secondary).padding(.top, Scale.lead)
            if !detail.warnings.isEmpty {
                HStack(spacing: Scale.space) {
                    ForEach(detail.warnings, id: \.self) { warning in
                        Text(warning).font(.system(size: Scale.small, weight: .semibold))
                            .foregroundStyle(Core.ItemState.failed.color)
                            .padding(.horizontal, Scale.pad).frame(height: Scale.button)
                            .background(Core.ItemState.failed.color.opacity(0.15), in: Capsule())
                    }
                }
                .padding(.top, Scale.pad)
            }
            ForEach(detail.graphs, id: \.title) { graph in
                HeadLine(title: graph.title, right: graph.words).monospacedDigit()
                    .padding(.top, Scale.wide).padding(.bottom, Scale.space)
                ChartView(chart: graph.chart).padding(Scale.pad).modifier(Boxed())
            }
            if !detail.facts.isEmpty {
                HeadLine(title: "Details").padding(.top, Scale.wide).padding(.bottom, Scale.lead)
                ForEach(detail.facts, id: \.name) { fact in
                    HStack {
                        Text(fact.name).foregroundStyle(.secondary)
                        Spacer(minLength: Scale.wide)
                        Text(fact.words).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                            .help(fact.words)
                    }
                    .monospacedDigit().frame(height: Scale.row)
                }
            }
            HStack(spacing: Scale.space) {
                button("Go to Tab\(detail.number.map { " \($0)" } ?? "")", .primary) { act(.goTo(detail.tab)) }
                if let ending = detail.ending {
                    button(ending.words, Core.ItemState.failed.color) {
                        act(.offer(ending.offer, on: ending.target))
                    }
                }
            }
            .padding(.top, Scale.wide)
            if !detail.graphs.isEmpty {
                Text("100% CPU is one core. Memory two processes share counts in both.")
                    .font(.system(size: Scale.small)).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, Scale.wide)
            }
        }
    }

    private func button(_ words: String, _ color: Color, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Text(words).fontWeight(.medium).foregroundStyle(color)
                .padding(.horizontal, Scale.wide).frame(height: Scale.field)
                .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
        }
        .buttonStyle(Bare()).focusable(false).lit()
    }
}
