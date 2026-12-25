import Charts
import SwiftUI
import SwitchboardKit

/// Mission control's Usage (board 265): the chosen section's use over time as
/// a chart, the limits and the requests by service under it, and the section's
/// table beside with the chosen row's details.
struct UsageView: View {
    let control: MissionControl
    let board: UsageBoard
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        GeometryReader { room in
            // Never more than the charts keep.
            let width = min(control.besideWidth, room.size.width / 2)
            HStack(spacing: 0) {
                ScrollViewReader { scroll in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 0) {
                            chart.id(Self.top)
                            limits.padding(.top, 18)
                            if let services = board.services {
                                ServicesView(
                                    services: services, chosen: chosen, isNarrow: room.size.width - width < 480,
                                    press: press, menu: menu
                                )
                                .padding(.top, 20)
                            }
                        }
                        .padding(.horizontal, 20).padding(.vertical, 16)
                        .frame(minHeight: room.size.height, alignment: .topLeading)
                        .background(RightClick { act(.viewMenu(MissionControl.usage)) })
                    }
                    .onChange(of: chosen) { _, now in
                        guard let now, board.section == .services else { return scroll.scrollTo(Self.top, anchor: .top) }
                        scroll.scrollTo(now)
                    }
                }
                .frame(width: max(0, room.size.width - width - 5))
                Edge(width: width, isAtRight: true) { act(.list($0)) }
                SectionPane(board: board, control: control, chosen: chosen, press: press, menu: menu, act: act)
                    .frame(width: width)
                    .background(RightClick { act(.viewMenu(MissionControl.usage)) })
            }
            .onChange(of: room.size.width / 2, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    private static let top = "chart"
    private var chosen: String? { control.chosen(in: MissionControl.usage)?.id }
    private func press(_ row: String) { act(.press(row: row, in: MissionControl.usage)) }
    private func menu(_ row: String) { act(.rowMenu(row: row, in: MissionControl.usage)) }

    private var chart: some View {
        let sections = control.sections(of: MissionControl.usage)
        let all = UsageBoard.Section.allCases.filter { section in sections.contains { $0.title == section.rawValue } }
        return VStack(alignment: .leading, spacing: 0) {
            let title = VStack(alignment: .leading, spacing: 0) {
                Text(board.chart.title).font(.system(size: 15, weight: .semibold))
                Text(board.chart.about).font(.system(size: 12)).foregroundStyle(.secondary)
            }.lineLimit(1)
            let choice = Segments(all: all, chosen: board.section) { $0.rawValue } choose: { section in
                let first = sections.first { $0.title == section.rawValue }?.rows.first
                if let first, section != board.section { press(first.id) }
            }
            ViewThatFits(in: .horizontal) {
                HStack {
                    title
                    Spacer(minLength: 12)
                    choice
                }
                VStack(alignment: .leading, spacing: 10) {
                    title
                    choice
                }
            }
            if board.chart.series.count > 1 {
                Flow(gap: 6) {
                    ForEach(board.chart.series) { series in
                        HStack(spacing: 6) {
                            Swatch(color: series.color)
                            Text(series.name).lineLimit(1).truncationMode(.tail).frame(maxWidth: 160, alignment: .leading)
                                .fixedSize(horizontal: true, vertical: false)
                        }
                        .padding(.trailing, 10)
                    }
                }
                .font(.system(size: 11.5)).padding(.top, 12)
            }
            // A bar only chooses: a press on a row already chosen opens its menu.
            UseChart(chart: board.chart, chosen: chosen, press: press)
                .frame(height: 230).padding(.top, 10)
        }
    }

    @ViewBuilder private var limits: some View {
        if !board.limits.isEmpty {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 220), spacing: 12)], spacing: 12) {
                ForEach(board.limits) { LimitCard(limit: $0) }
            }
        }
    }
}

/// The colors that tell a chart's parts apart, each told from its neighbors
/// with any color vision, in light and in dark.
private enum Palette {
    private static let light: [UInt32] = [
        0x257DE0, 0xF47230, 0x00B894, 0xF2A600, 0xEE7FAC, 0x008A17, 0x6A4CE2, 0xEC4647,
    ]
    private static let dark: [UInt32] = [
        0x338CED, 0xE76624, 0x00A888, 0xD28E05, 0xE24D8B, 0x0AAC23, 0x9887EF, 0xEB6263,
    ]

    static func color(_ at: Int?, _ scheme: ColorScheme) -> Color {
        let all = scheme == .dark ? dark : light
        guard let at, all.indices.contains(at) else { return Color(nsColor: .systemGray) }
        let part = { (shift: UInt32) in Double(all[at] >> shift & 0xFF) / 255 }
        return Color(.sRGB, red: part(16), green: part(8), blue: part(0))
    }
}

private struct Swatch: View {
    let color: Int?
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        RoundedRectangle(cornerRadius: 2).fill(Palette.color(color, scheme)).frame(width: 9, height: 9)
    }
}

/// A choice of a few, side by side.
struct Segments<Choice: Hashable>: View {
    let all: [Choice]
    let chosen: Choice
    let words: (Choice) -> String
    let choose: (Choice) -> Void

    var body: some View {
        HStack(spacing: 0) {
            ForEach(all, id: \.self) { choice in
                let isChosen = choice == chosen
                Button { choose(choice) } label: {
                    Text(words(choice)).font(.system(size: 12, weight: .medium))
                        .foregroundStyle(isChosen ? .primary : .secondary)
                        .padding(.horizontal, 12).frame(height: 22)
                        .background(
                            isChosen ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.clear),
                            in: RoundedRectangle(cornerRadius: 6))
                }
                .buttonStyle(Bare()).focusable(false).lit().pointed(isChosen ? .arrow : .pointingHand)
                .accessibilityAddTraits(isChosen ? .isSelected : [])
            }
        }
        .padding(2).background(.quaternary, in: RoundedRectangle(cornerRadius: 8)).fixedSize()
    }
}

// MARK: The chart

private struct UseChart: View {
    let chart: UsageBoard.Chart
    let chosen: String?
    let press: (String) -> Void
    @Environment(\.colorScheme) private var scheme
    @State private var pointed: Int?

    /// What a click on a bar chooses.
    private func row(of bar: Int?) -> String? {
        let most = chart.bars.first { $0.id == bar }?.most
        return most == chosen ? nil : most
    }

    /// The space between a bar's parts, of the whole height.
    private static let gap = 0.009

    var body: some View {
        let top = chart.bars.map(\.total).max() ?? 0
        Chart {
            ForEach(chart.bars) { bar in
                let last = bar.parts.count - 1
                let inset = bar.end.timeIntervalSince(bar.start) * 0.14
                ForEach(Array(bar.parts.enumerated()), id: \.offset) { at, part in
                    let isTop = at == last
                    let to = isTop ? part.to : max(part.from, part.to - top * Self.gap)
                    RectangleMark(
                        xStart: .value("From", bar.start.addingTimeInterval(inset)),
                        xEnd: .value("To", bar.end.addingTimeInterval(-inset)),
                        yStart: .value("Under it", part.from), yEnd: .value("Used", to)
                    )
                    .foregroundStyle(Palette.color(part.series.color, scheme))
                    .opacity(pointed == nil || pointed == bar.id ? 1 : 0.55)
                    .clipShape(
                        UnevenRoundedRectangle(topLeadingRadius: isTop ? 3 : 0, topTrailingRadius: isTop ? 3 : 0))
                    .accessibilityLabel("\(bar.words), \(part.series.name)")
                    .accessibilityValue(chart.words(part.to - part.from))
                }
            }
        }
        .chartXScale(domain: (chart.bars.first?.start ?? .now)...(chart.bars.last?.end ?? .now))
        .chartYScale(domain: .automatic(includesZero: true))
        .chartXAxis {
            AxisMarks(values: chart.ticks.map(\.at)) { value in
                let words = chart.ticks.indices.contains(value.index) ? chart.ticks[value.index].words : ""
                AxisValueLabel(anchor: isDaily ? .top : .topLeading) { Text(words).font(.system(size: 10.5)) }
            }
        }
        .chartYAxis {
            AxisMarks(position: .leading, values: .automatic(desiredCount: 4)) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 1)).foregroundStyle(Color(nsColor: .separatorColor))
                AxisValueLabel {
                    if let amount = value.as(Double.self) { Text(chart.words(amount)).font(.system(size: 10.5)) }
                }
            }
        }
        .chartOverlay { proxy in
            GeometryReader { room in
                if let frame = proxy.plotFrame.map({ room[$0] }) {
                    Rectangle().fill(.clear).contentShape(Rectangle())
                        .onContinuousHover { hover in
                            if case .active(let at) = hover { pointed = bar(at.x - frame.minX, proxy) } else { pointed = nil }
                        }
                        .onTapGesture { at in
                            if let row = row(of: bar(at.x - frame.minX, proxy)) { press(row) }
                        }
                        .pointed(when: row(of: pointed) != nil)
                    if let bar = chart.bars.first(where: { $0.id == pointed }), let x = proxy.position(forX: bar.end) {
                        let isRight = x < frame.width / 2
                        BarBox(bar: bar, chart: chart)
                            .frame(width: frame.width / 2, alignment: isRight ? .topLeading : .topTrailing)
                            .offset(
                                x: isRight
                                    ? frame.minX + x + 6
                                    : frame.minX + (proxy.position(forX: bar.start) ?? x) - 6 - frame.width / 2)
                            .allowsHitTesting(false)
                    }
                }
            }
        }
        .overlay {
            if top == 0 { Text(chart.empty).foregroundStyle(.secondary) }
        }
    }

    /// Whether a label stands under its bar's middle.
    private var isDaily: Bool { chart.ticks.first.map { $0.at != chart.bars.first?.start } ?? false }

    private func bar(_ x: Double, _ proxy: ChartProxy) -> Int? {
        guard let at = proxy.value(atX: x, as: Date.self) else { return nil }
        return chart.bars.first { $0.start <= at && at < $0.end && !$0.parts.isEmpty }?.id
    }
}

/// What a bar the mouse is over is made of.
private struct BarBox: View {
    let bar: UsageBoard.Bar
    let chart: UsageBoard.Chart

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            line(Text(bar.words).fontWeight(.semibold), bar.total)
            ForEach(bar.parts.reversed(), id: \.series.id) { part in
                line(
                    HStack(spacing: 6) {
                        Swatch(color: part.series.color)
                        Text(part.series.name).foregroundStyle(.secondary)
                    }, part.to - part.from)
            }
        }
        .font(.system(size: 11.5)).padding(10).frame(maxWidth: 230)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
    }

    private func line(_ name: some View, _ amount: Double) -> some View {
        HStack {
            name.lineLimit(1)
            Spacer(minLength: 12)
            Text(chart.words(amount)).monospacedDigit().fixedSize()
        }
    }
}

// MARK: Under the chart

private struct LimitCard: View {
    let limit: UsageBoard.Limit

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack {
                Text(limit.name).lineLimit(1)
                Spacer(minLength: 8)
                Text("\(Int(limit.used.rounded()))%").monospacedDigit()
            }
            .fontWeight(.semibold)
            GeometryReader { room in
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Capsule().fill(color).frame(width: room.size.width * min(max(limit.used / 100, 0), 1))
                }
            }
            .frame(height: 6)
            Text(limit.line).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1).help(limit.line)
        }
        .padding(.horizontal, 14).padding(.vertical, 11).modifier(Boxed())
        .accessibilityElement(children: .combine)
    }

    private var color: Color {
        switch limit.state {
        case .fine: .accentColor
        case .near: Core.ItemState.needsYou.color
        case .reached: Core.ItemState.failed.color
        }
    }
}

private struct ServicesView: View {
    let services: UsageBoard.Services
    let chosen: String?
    /// With no room for how each was asked, which its details say.
    let isNarrow: Bool
    let press: (String) -> Void
    let menu: (String) -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HeadLine(title: "Requests", right: services.about).padding(.bottom, 6)
            line(Text("Service"), Text("How"), Text(services.columns[0]), Text(services.columns[1]))
                .font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary).frame(height: 26)
            Divider()
            ForEach(Array(services.rows.enumerated()), id: \.element.id) { at, row in
                let isChosen = row.id == chosen
                line(
                    Text(row.name), Text(row.how).foregroundStyle(.secondary).help(row.how), steps(row.steps),
                    Text(row.count))
                .font(.system(size: 12.5)).monospacedDigit().frame(height: 30)
                .background(
                    isChosen ? AnyShapeStyle(.quaternary) : at % 2 == 1 ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear),
                    in: RoundedRectangle(cornerRadius: 7))
                .modifier(
                    ItemMouse(id: row.id, isChosen: isChosen, press: { press(row.id) }, menu: { menu(row.id) }))
            }
        }
    }

    private func line(_ name: some View, _ how: some View, _ steps: some View, _ count: some View) -> some View {
        HStack(spacing: 0) {
            Group {
                name.frame(maxWidth: isNarrow ? .infinity : 150, alignment: .leading)
                if !isNarrow { how.frame(maxWidth: .infinity, alignment: .leading) }
                steps.frame(width: isNarrow ? 80 : 130, alignment: .leading)
                count.frame(width: 50, alignment: .trailing)
            }
            .lineLimit(1).padding(.horizontal, 10)
        }
    }

    private func steps(_ shares: [Double]) -> some View {
        let gap = shares.count > 12 ? 1.0 : 4.0
        return HStack(alignment: .bottom, spacing: gap) {
            ForEach(Array(shares.enumerated()), id: \.offset) { _, share in
                RoundedRectangle(cornerRadius: gap / 2).fill(Palette.color(0, scheme))
                    .frame(maxWidth: 16).frame(height: share > 0 ? max(2, share * 19) : 0)
            }
        }
        .frame(height: 19, alignment: .bottom).accessibilityHidden(true)
    }
}

// MARK: Beside it

/// The chosen section's table, and the chosen row's details under it.
private struct SectionPane: View {
    let board: UsageBoard
    let control: MissionControl
    let chosen: String?
    let press: (String) -> Void
    let menu: (String) -> Void
    let act: (MissionControlView.Act) -> Void

    @Environment(\.look) private var look
    private static let row = 30.0

    var body: some View {
        GeometryReader { room in
            VStack(alignment: .leading, spacing: 0) {
                Text(board.section.rawValue).font(.system(size: 15, weight: .semibold)).padding(.horizontal, 10)
                let columns = board.table.columns
                line(Text(columns[0]), Text("\(columns[1]) \(Image(systemName: "chevron.down"))"), Text("Share"))
                    .font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary)
                    .frame(height: 26).padding(.top, 8)
                Divider()
                table(atMost: room.size.height * 0.55)
                Divider()
                line(Text("Total"), Text(board.table.total), Text(""))
                    .font(.system(size: 12.5, weight: .semibold)).monospacedDigit().frame(height: Self.row)
                if let detail = board.detail {
                    details(detail, room.size.width - 24).id(chosen)
                }
            }
            .padding(.horizontal, 12).padding(.top, 16)
            .frame(width: room.size.width, height: room.size.height, alignment: .topLeading)
            .onChange(of: max(1, Int(room.size.height * 0.55 / Self.row)), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private func details(_ detail: UsageBoard.Detail, _ width: Double) -> some View {
        ScrolledText(
            top: control.beside.top, last: control.beside.last, moved: { act(.scroll($0)) },
            fits: { act(.fits(last: $0, rows: $1)) }
        ) {
            DetailView(detail: detail).padding(.horizontal, 10).frame(width: width, alignment: .topLeading)
                // A hosting view of its own, which takes none of it.
                .environment(\.look, look)
        }
        .modifier(Ring(isOn: control.focus == .beside, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    @ViewBuilder private func table(atMost height: Double) -> some View {
        if board.table.rows.isEmpty {
            Text(control.filter == nil ? board.chart.empty : "Nothing matches")
                .foregroundStyle(.secondary).padding(10)
        } else {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(Array(board.table.rows.enumerated()), id: \.element.id) { at, row in
                            entry(row, isStriped: at % 2 == 1)
                        }
                    }
                }
                .frame(height: min(Double(board.table.rows.count) * Self.row, height))
                .onChange(of: chosen, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
            }
        }
    }

    private func entry(_ row: UsageBoard.Row, isStriped: Bool) -> some View {
        let isChosen = row.id == chosen
        return line(
            HStack(spacing: 8) {
                Swatch(color: row.color)
                Text(row.name).help(row.name)
            },
            Text(row.amount), Text(row.share).foregroundStyle(.secondary)
        )
        .font(.system(size: 12.5)).monospacedDigit().frame(height: Self.row)
        .background(
            isChosen ? AnyShapeStyle(.quaternary) : isStriped ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: 7))
        .modifier(Ring(isOn: isChosen, radius: 7))
        .modifier(ItemMouse(id: row.id, isChosen: isChosen, press: { press(row.id) }, menu: { menu(row.id) }))
    }

    private func line(_ name: some View, _ amount: some View, _ share: some View) -> some View {
        HStack(spacing: 0) {
            name.frame(maxWidth: .infinity, alignment: .leading)
            amount.frame(width: 80, alignment: .trailing)
            share.frame(width: 52, alignment: .trailing)
        }
        .lineLimit(1).padding(.horizontal, 10)
    }
}

private struct DetailView: View {
    let detail: UsageBoard.Detail

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            let key = detail.number.map { $0 < 10 ? "M-\($0)".withMacKeys : "\($0)" }
            HeadLine(title: detail.name, right: key ?? "").padding(.top, 16).padding(.bottom, 6)
            ForEach(detail.facts, id: \.name) { fact in
                HStack(spacing: 7) {
                    Text(fact.name).foregroundStyle(.secondary).frame(width: 66, alignment: .leading)
                    Text(fact.words).help(fact.words)
                    Spacer(minLength: 0)
                }
                .frame(height: 24)
            }
            if !detail.list.isEmpty {
                HeadLine(title: detail.listTitle, right: "\(detail.list.count)").padding(.top, 16).padding(.bottom, 6)
                ForEach(Array(detail.list.enumerated()), id: \.offset) { _, one in
                    HStack(spacing: 7) {
                        Text(one.name).help(one.name)
                        Spacer(minLength: 8)
                        Text(one.words).foregroundStyle(.secondary).fixedSize()
                    }
                    .frame(height: 24)
                }
            }
        }
        .font(.system(size: 13)).lineLimit(1).monospacedDigit().padding(.bottom, 16)
    }
}
