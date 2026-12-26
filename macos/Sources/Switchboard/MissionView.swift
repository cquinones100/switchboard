import SwiftUI
import SwitchboardKit

/// What mission control's window shows, as the server last said.
final class MissionModel: ObservableObject {
    @Published var mission: Mission?
    @Published var look = Look(theme: .dark)
    /// Where the chosen item is drawn, which its menu opens beside.
    var chosen: CGRect?
}

/// Mission control: its list of views, and the view in front as sections or
/// columns of cards and rows, with what is chosen beside them (boards 238
/// and 239). Everything it holds and what is chosen is the server's.
struct MissionView: View {
    @ObservedObject var model: MissionModel
    let pictures: Pictures
    let act: (MissionAct) -> Void
    let open: (URL) -> Void

    var body: some View {
        if let mission = model.mission {
            HStack(spacing: 0) {
                ViewsList(mission: mission, act: act).frame(width: 208)
                Divider()
                VStack(spacing: 0) {
                    MissionBar(mission: mission, act: act)
                    Divider()
                    views(mission)
                    if let note = mission.note {
                        Divider()
                        Text(note.withMacKeys).font(.system(size: Scale.plain)).foregroundStyle(model.look.dim)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, Scale.wide).padding(.vertical, Scale.space)
                    }
                }
            }
            .background(model.look.window)
            .environment(\.look, model.look)
            .environment(\.openURL, OpenURLAction { url in
                open(url)
                return .handled
            })
            .ignoresSafeArea()
            .onPreferenceChange(ChosenFrame.self) { model.chosen = $0 }
        }
    }

    @ViewBuilder private func views(_ mission: Mission) -> some View {
        let isAlone = mission.views.count == 1
        let across = mission.views.count > 3 ? 2 : max(1, mission.views.count)
        let rows = stride(from: 0, to: mission.views.count, by: across).map {
            Array(mission.views[$0..<min($0 + across, mission.views.count)])
        }
        VStack(spacing: Scale.hairline) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(spacing: Scale.hairline) {
                    ForEach(row, id: \.cell) { view in
                        OneView(
                            view: view, isAlone: isAlone,
                            hasKeys: mission.keys == .list && view.front, keys: mission.keys,
                            pictures: pictures, act: act
                        )
                        .background(model.look.window)
                        // A view keeps its place until another is in front.
                        .id(view.place)
                    }
                }
            }
        }
        .background(isAlone ? .clear : model.look.line)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct ChosenFrame: PreferenceKey {
    static let defaultValue: CGRect? = nil
    static func reduce(value: inout CGRect?, nextValue: () -> CGRect?) {
        value = nextValue() ?? value
    }
}

/// Words side by side, the chips among them drawn as chips.
struct WordsView: View {
    @Environment(\.look) private var look
    @Environment(\.namesKeys) private var namesKeys
    let words: [Mission.Words]
    var lines: Int? = 1

    private struct Part {
        var text: Text
        let chip: Mission.Words?
    }

    /// The half circles a terminal ends a chip with are drawn as its shape.
    private func bare(_ text: String) -> String {
        String(text.unicodeScalars.filter { !["\u{E0B6}", "\u{E0B4}"].contains($0) }.map(Character.init))
    }

    private var parts: [Part] {
        var parts: [Part] = []
        for one in words {
            let said = namesKeys ? bare(one.text).withMacKeys : bare(one.text)
            if said.isEmpty { continue }
            if one.chip {
                let name = said.trimmingCharacters(in: .whitespaces)
                // The blank cells at a chip's ends, where no half circle is.
                if name.isEmpty { continue }
                parts.append(Part(text: Text(name), chip: one))
                continue
            }
            let text = Text(said).foregroundStyle(look.color(one.fg))
                .fontWeight(one.bold ? .semibold : nil)
            if let last = parts.last, last.chip == nil {
                parts[parts.count - 1].text = last.text + text
            } else {
                parts.append(Part(text: text, chip: nil))
            }
        }
        return parts
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
            ForEach(Array(parts.enumerated()), id: \.offset) { _, part in
                if part.chip != nil {
                    part.text.font(.system(size: Scale.small, weight: .medium)).foregroundStyle(look.text)
                        .lineLimit(1).fixedSize()
                        .padding(.horizontal, Scale.space).padding(.vertical, Scale.lead)
                        .background(look.line, in: Capsule())
                } else {
                    part.text.lineLimit(lines)
                }
            }
        }
    }
}

/// The lead of an item: its mark, its number and its name, apart.
private struct Lead: View {
    let words: [Mission.Words]
    let lines: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
            ForEach(Array(words.enumerated()), id: \.offset) { _, one in
                WordsView(words: [one], lines: lines)
            }
        }
    }
}

private struct ViewsList: View {
    @Environment(\.look) private var look
    let mission: Mission
    let act: (MissionAct) -> Void

    private var hasKeys: Bool { [.views, .viewsFilter].contains(mission.keys) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Scale.lead) {
                if let filter = mission.nav_filter {
                    TypedText(
                        typed: filter, placeholder: "Filter", hasKeys: mission.keys == .viewsFilter
                    )
                    .padding(.horizontal, Scale.pad).frame(height: Scale.row)
                    .background(look.field, in: RoundedRectangle(cornerRadius: Scale.round)).pointed(.iBeam)
                }
                ForEach(Array(mission.groups.enumerated()), id: \.offset) { _, group in
                    Text(group.name).font(.system(size: Scale.small, weight: .semibold))
                        .foregroundStyle(look.dim).padding(.horizontal, Scale.pad).padding(.top, Scale.pad)
                        .padding(.bottom, Scale.lead)
                    ForEach(group.views, id: \.place) { row($0) }
                }
            }
            .padding(Scale.pad).padding(.top, Scale.top)
        }
        .font(.system(size: Scale.text))
        .opacity(hasKeys ? 1 : 0.62)
        .background(look.list)
    }

    private func row(_ view: Mission.Named) -> some View {
        let isFront = mission.views.contains { $0.front && $0.place == view.place }
        return Button { act(.view(view.place)) } label: {
            HStack {
                Text(view.title).foregroundStyle(look.text).lineLimit(1)
                Spacer(minLength: Scale.space)
                if let count = view.count { WordsView(words: [count]).font(.system(size: Scale.plain)) }
            }
            .padding(.horizontal, Scale.pad).frame(height: Scale.row)
            .background(isFront ? look.chosen : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
        }
        .buttonStyle(Bare()).focusable(false).lit()
        .onRightClick { act(.viewMenu(view.place)) }
        .accessibilityAddTraits(isFront ? .isSelected : [])
    }
}

private struct MissionBar: View {
    @Environment(\.look) private var look
    let mission: Mission
    let act: (MissionAct) -> Void

    var body: some View {
        HStack(spacing: Scale.wide) {
            VStack(alignment: .leading, spacing: Scale.lead) {
                Text(mission.title).font(.system(size: Scale.title, weight: .semibold))
                    .foregroundStyle(look.text)
                if !mission.subtitle.isEmpty {
                    WordsView(words: mission.subtitle).font(.system(size: Scale.small))
                }
            }
            Spacer()
            if let naming = mission.naming {
                Text("Go to: \(naming)").font(.system(size: Scale.text)).foregroundStyle(look.accent).pointed(.iBeam)
            }
            if mission.filters {
                Button { act(.filter) } label: {
                    HStack {
                        TypedText(
                            typed: mission.filter, placeholder: "Filter",
                            hasKeys: mission.keys == .filter)
                        if mission.filter == nil {
                            Text("/").foregroundStyle(look.dim)
                        }
                    }
                    .font(.system(size: Scale.text)).padding(.horizontal, Scale.pad)
                    .frame(width: 200, height: Scale.field)
                    .background(look.card, in: RoundedRectangle(cornerRadius: Scale.round))
                    .overlay {
                        RoundedRectangle(cornerRadius: Scale.round)
                            .stroke(mission.keys == .filter ? look.accent : .clear)
                    }
                }
                .buttonStyle(Bare()).focusable(false).pointed(.iBeam)
            }
            if let front = mission.views.first(where: \.front) {
                Button { act(.viewMenu(front.place)) } label: {
                    Image(systemName: "ellipsis").foregroundStyle(look.dim)
                        .frame(width: Scale.field, height: Scale.field)
                }
                .buttonStyle(Bare()).focusable(false).lit().help("What to do with this view (m)")
                .accessibilityLabel("What to do with this view")
            }
        }
        .padding(.horizontal, Scale.wide).frame(height: Scale.top)
    }
}

/// One view: its items and what is chosen beside them.
private struct OneView: View {
    @Environment(\.look) private var look
    let view: Mission.Shown
    let isAlone: Bool
    let hasKeys: Bool
    let keys: Mission.Keys
    @ObservedObject var pictures: Pictures
    let act: (MissionAct) -> Void

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                if !isAlone {
                    Text(view.title).font(.system(size: Scale.text, weight: .semibold))
                        .foregroundStyle(view.front ? look.accent : look.dim)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, Scale.wide).padding(.top, Scale.pad)
                        // It only gives the view the keys, so the arrow stays.
                        .contentShape(Rectangle()).onTapGesture { act(.cell(view.cell)) }
                }
                ForEach(Array(view.says.enumerated()), id: \.offset) { _, said in
                    WordsView(words: [said], lines: nil).font(.system(size: Scale.text))
                        .textSelection(.enabled).padding(.horizontal, Scale.wide).padding(.top, Scale.pad)
                        .environment(\.namesKeys, true)
                }
                if !view.sections.isEmpty { items }
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .contentShape(Rectangle())
            .background(RightClick { act(.viewMenu(view.place)) })
            if let beside = view.beside {
                BesideView(
                    beside: beside, hasKeys: keys == .beside, isInFront: view.front,
                    pictures: pictures, act: act)
            }
        }
        .opacity(view.front || isAlone ? 1 : 0.7)
        .environment(\.namesKeys, view.own)
    }

    private var items: some View {
        ScrollViewReader { scroll in
            ScrollView {
                VStack(alignment: .leading, spacing: Scale.wide) {
                    if view.board { board }
                    ForEach(Array(listed.enumerated()), id: \.offset) { _, section in
                        SectionView(section: section, view: view, press: press, menu: menu)
                    }
                    if !view.totals.isEmpty {
                        Divider()
                        CellsRow(cells: view.totals, view: view).fontWeight(.semibold)
                    }
                }
                .padding(Scale.wide)
            }
            .onChange(of: view.chosen, initial: true) { scroll.scrollTo(Item.id(view.chosen)) }
        }
    }

    private var listed: [Mission.Section] { view.sections.filter { !view.board || $0.under } }

    /// A press on another view gives it the keys as it chooses the item.
    private func press(_ at: Int) {
        act(view.front ? .row(at) : .cellRow(view.cell, at))
    }

    private func menu(_ at: Int) {
        if !view.front { act(.cell(view.cell)) }
        act(.rowMenu(at))
    }

    private var board: some View {
        HStack(alignment: .top, spacing: Scale.wide) {
            ForEach(Array(view.sections.filter { !$0.under }.enumerated()), id: \.offset) { _, column in
                VStack(alignment: .leading, spacing: Scale.space) {
                    SectionTitle(section: column, view: view, press: press)
                    ForEach(column.items, id: \.at) { entry in
                        CardView(entry: entry, isChosen: entry.at == view.chosen && view.front)
                            .modifier(Item(at: entry.at, view: view, press: press, menu: menu))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
    }
}

/// An item takes the mouse, and says where it is while it is chosen.
private struct Item: ViewModifier {
    /// What it is scrolled to by, no section's place.
    static func id(_ at: Int) -> String { "item \(at)" }

    let at: Int
    let view: Mission.Shown
    let press: (Int) -> Void
    let menu: (Int) -> Void

    func body(content: Content) -> some View {
        let isChosen = at == view.chosen && view.front
        content.contentShape(Rectangle()).lit()
            .onClick { press(at) }
            .onRightClick { menu(at) }
            .background {
                if isChosen {
                    GeometryReader { place in
                        Color.clear.preference(key: ChosenFrame.self, value: place.frame(in: .global))
                    }
                }
            }
            .id(Item.id(at))
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
    }
}

private struct SectionTitle: View {
    @Environment(\.look) private var look
    let section: Mission.Section
    let view: Mission.Shown
    let press: (Int) -> Void

    var body: some View {
        if !section.title.isEmpty {
            let title = HStack(spacing: Scale.space) {
                Lead(words: section.title, lines: 1)
                if let count = section.count {
                    Text("\(count)").foregroundStyle(look.dim).fontWeight(.regular)
                }
                Spacer(minLength: 0)
            }
            .font(.system(size: Scale.text, weight: .semibold)).padding(.vertical, Scale.lead)
            if let at = section.at {
                // One the choice rests on, opened by it.
                title.padding(.horizontal, Scale.pad)
                    .background(
                        at == view.chosen ? look.chosen : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
                    .modifier(Item(at: at, view: view, press: press, menu: press))
            } else {
                title
            }
        }
    }
}

private struct SectionView: View {
    let section: Mission.Section
    let view: Mission.Shown
    let press: (Int) -> Void
    let menu: (Int) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: section.cards && !section.under ? Scale.gap : Scale.lead) {
            SectionTitle(section: section, view: view, press: press)
            if section.cards && !section.under {
                cards
            } else {
                if !view.columns.isEmpty { CellsRow(cells: view.columns.map(\.heading), view: view) }
                ForEach(section.items, id: \.at) { entry in
                    RowView(entry: entry, view: view, isOneLine: section.under)
                        .modifier(Item(at: entry.at, view: view, press: press, menu: menu))
                }
            }
        }
    }

    private var cards: some View {
        let across = max(1, view.across)
        let columns = Array(
            repeating: GridItem(.flexible(), spacing: Scale.gap, alignment: .top), count: across)
        return LazyVGrid(columns: columns, alignment: .leading, spacing: Scale.gap) {
            ForEach(section.items, id: \.at) { entry in
                CardView(entry: entry, isChosen: entry.at == view.chosen && view.front)
                    .modifier(Item(at: entry.at, view: view, press: press, menu: menu))
            }
        }
    }
}

private struct CardView: View {
    @Environment(\.look) private var look
    let entry: Mission.Entry
    let isChosen: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.space) {
            HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
                Lead(words: entry.lead, lines: 2).font(.system(size: Scale.text, weight: .medium))
                Spacer(minLength: Scale.lead)
                WordsView(words: entry.right).font(.system(size: Scale.small)).layoutPriority(1)
            }
            ForEach(Array(entry.body.enumerated()), id: \.offset) { _, paragraph in
                VStack(alignment: .leading, spacing: Scale.lead) {
                    if let label = paragraph.label {
                        WordsView(words: [label]).font(.system(size: Scale.small))
                    }
                    WordsView(words: paragraph.words, lines: 3).font(.system(size: Scale.text))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if !entry.foot.isEmpty { WordsView(words: entry.foot).font(.system(size: Scale.small)) }
        }
        .padding(Scale.pad).frame(maxWidth: .infinity, alignment: .topLeading)
        .background(isChosen ? look.chosen : look.card, in: RoundedRectangle(cornerRadius: Scale.corner))
        .overlay {
            RoundedRectangle(cornerRadius: Scale.corner)
                .stroke(isChosen ? look.accent : look.line, lineWidth: isChosen ? 1.5 : 1)
        }
    }
}

private struct RowView: View {
    @Environment(\.look) private var look
    let entry: Mission.Entry
    let view: Mission.Shown
    let isOneLine: Bool

    var body: some View {
        let isChosen = entry.at == view.chosen && view.front
        // A row of a board's week says all it does on its one line.
        let under = isOneLine ? [] : entry.body
        VStack(alignment: .leading, spacing: Scale.lead) {
            if entry.cells.isEmpty {
                HStack(alignment: .firstTextBaseline, spacing: Scale.pad) {
                    Lead(words: entry.lead, lines: 1)
                    if isOneLine { WordsView(words: entry.body.flatMap(\.words)) }
                    Spacer(minLength: Scale.space)
                    WordsView(words: entry.foot).font(.system(size: Scale.plain)).layoutPriority(1)
                    WordsView(words: entry.right).font(.system(size: Scale.plain)).layoutPriority(1)
                }
            } else {
                CellsRow(cells: entry.cells, view: view)
            }
            ForEach(Array(under.enumerated()), id: \.offset) { _, paragraph in
                let label = paragraph.label.map { [$0] } ?? []
                HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
                    WordsView(words: label)
                    WordsView(words: paragraph.words, lines: isChosen ? 8 : 2)
                }
                .font(.system(size: Scale.plain)).padding(.leading, 2 * Scale.pad)
            }
        }
        .font(.system(size: Scale.text)).padding(.horizontal, Scale.pad).padding(.vertical, Scale.lead)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(isChosen ? look.chosen : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
        .overlay {
            RoundedRectangle(cornerRadius: Scale.round).stroke(isChosen ? look.accent : .clear)
        }
    }
}

/// A table's row: its columns as wide as what they hold, the first taking
/// the room left.
private struct CellsRow: View {
    @Environment(\.look) private var look
    let cells: [String]
    let view: Mission.Shown

    private func width(_ column: Int) -> CGFloat {
        let held = view.sections.flatMap(\.items).map(\.cells) + [view.totals]
        let texts = held.compactMap { $0.indices.contains(column) ? $0[column] : nil }
        let heading = view.columns.indices.contains(column) ? view.columns[column].heading : ""
        let longest = (texts + [heading]).map(\.count).max() ?? 0
        return CGFloat(min(longest, 36)) * 7.5 + 8
    }

    var body: some View {
        HStack(spacing: Scale.wide) {
            ForEach(Array(cells.enumerated()), id: \.offset) { column, cell in
                let isRight = view.columns.indices.contains(column) && view.columns[column].right
                let text = Text(cell).lineLimit(1).font(.system(size: Scale.text).monospacedDigit())
                    .foregroundStyle(look.text)
                if column == 0 {
                    text.frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    text.frame(width: width(column), alignment: isRight ? .trailing : .leading)
                }
            }
        }
    }
}

/// What is chosen, beside the items, its edge dragged to make it wider.
private struct BesideView: View {
    @Environment(\.look) private var look
    let beside: Mission.Beside
    let hasKeys: Bool
    let isInFront: Bool
    @ObservedObject var pictures: Pictures
    let act: (MissionAct) -> Void
    @Environment(\.openURL) private var openURL

    /// Told the server, which scrolls it by lines, of the view in front alone.
    private func fits(_ last: Int, _ rows: Int) {
        if isInFront { act(.fits(last: last, rows: rows)) }
    }
    @State private var dragged: CGFloat?

    /// A column of the server's, in points.
    private static let column = 7.0
    private static let edge = Scale.hairline + 2 * Scale.lead
    private var width: CGFloat { CGFloat(beside.cols ?? usual) * Self.column }

    /// As wide as the lines a view drew, which don't wrap.
    private var usual: Int {
        guard case .lines(let lines) = beside.text else { return 48 }
        let longest = lines.map { $0.reduce(0) { $0 + $1.text.count } }.max() ?? 0
        return min(max(48, longest + 5), 90)
    }

    /// What the edge and the padding leave of it.
    private var inside: CGFloat { width - Self.edge - Scale.pad }

    var body: some View {
        HStack(spacing: 0) {
            Rectangle().fill(hasKeys ? look.accent : look.line).frame(width: 1)
                .padding(.horizontal, Scale.lead).contentShape(Rectangle())
                .onHover { ($0 ? NSCursor.resizeLeftRight : .arrow).set() }
                .gesture(
                    DragGesture(minimumDistance: 1, coordinateSpace: .global)
                        .onChanged { drag in
                            let from = dragged ?? width
                            dragged = from
                            let to = max(24, Int((from - drag.translation.width) / Self.column))
                            if to != beside.cols { act(.resize(to)) }
                        }
                        .onEnded { _ in dragged = nil })
            VStack(alignment: .leading, spacing: Scale.space) {
                if !beside.title.isEmpty {
                    Text(beside.title).font(.system(size: Scale.title, weight: .semibold))
                        .foregroundStyle(look.text).fixedSize(horizontal: false, vertical: true)
                }
                if !beside.facts.isEmpty { WordsView(words: beside.facts).font(.system(size: Scale.plain)) }
                // Another item's starts anew, at its own place.
                text.id(beside.of)
            }
            .padding(.leading, Scale.pad).padding(.top, Scale.wide)
        }
        .frame(width: width)
    }

    @ViewBuilder private var text: some View {
        switch beside.text {
        case .markdown(let text, let diagrams):
            ScrolledText(
                top: beside.top, last: beside.last, moved: { act(.scroll($0)) }, fits: fits
            ) {
                MarkdownView(text: text, diagrams: diagrams, pictures: pictures)
                    // A hosting view of its own, which takes none of these.
                    .environment(\.look, look).environment(\.openURL, openURL)
                    .padding(.trailing, Scale.pad).padding(.bottom, Scale.wide)
                    // Its height is what the text takes at this width.
                    .frame(width: inside, alignment: .topLeading)
            }
        case .lines(let lines):
            LinesView(
                lines: lines, top: beside.top - beside.from, total: beside.total,
                moved: { act(.scroll($0)) }, fits: fits)
        }
    }
}

/// The lines a view drew, of which the server gives those around the first
/// shown (`top` among them): the trackpad scrolls them as the keys do, by
/// lines.
private struct LinesView: View {
    let lines: [[Mission.Words]]
    let top: Int
    let total: Int
    let moved: (Int) -> Void
    let fits: (_ last: Int, _ rows: Int) -> Void

    static let line = Scale.textLine

    var body: some View {
        GeometryReader { room in
            let rows = max(1, Int(room.size.height / Self.line))
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                    WordsView(words: line).fixedSize().frame(height: Self.line)
                }
            }
            .font(.system(size: Scale.small, design: .monospaced))
            .offset(y: -CGFloat(max(0, top)) * Self.line)
            .frame(width: room.size.width, height: room.size.height, alignment: .topLeading)
            .clipped()
            .overlay(Wheel(moved: moved))
            .onChange(of: [total, rows], initial: true) { fits(max(0, total - rows), rows) }
        }
    }
}

/// The trackpad's or the wheel's scroll over a view, by whole lines.
private struct Wheel: NSViewRepresentable {
    let moved: (Int) -> Void

    final class Catcher: NSView {
        var moved: (Int) -> Void = { _ in }
        private var left = 0.0

        override func hitTest(_ point: NSPoint) -> NSView? {
            NSApp.currentEvent?.type == .scrollWheel ? super.hitTest(point) : nil
        }

        override func scrollWheel(with event: NSEvent) {
            if event.phase == .began { left = 0 }
            left -= event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : LinesView.line)
            let by = Int(left / LinesView.line)
            guard by != 0 else { return }
            left -= Double(by) * LinesView.line
            moved(by)
        }
    }

    func makeNSView(context: Context) -> Catcher { Catcher() }
    func updateNSView(_ view: Catcher, context: Context) { view.moved = moved }
}

/// Text scrolled by the trackpad at the display's rate, and by the keys as
/// far down as the server has it: the two are kept at one place, by how much
/// of the way down it is.
struct ScrolledText<Content: View>: NSViewRepresentable {
    let top: Int
    let last: Int
    let moved: (Int) -> Void
    /// Told how far it scrolls and how much it shows, in the server's lines.
    var fits: (_ last: Int, _ rows: Int) -> Void = { _, _ in }
    @ViewBuilder let content: () -> Content

    final class Keeper {
        var top = 0
        var last = 0
        var moved: (Int) -> Void = { _ in }
        var fits: (Int, Int) -> Void = { _, _ in }
        var observers: [Any] = []
        private var waiting: DispatchWorkItem?
        private var told: [Int] = []

        deinit { observers.forEach(NotificationCenter.default.removeObserver) }

        /// Its text or its room is of another height.
        func laidOut(_ scroll: NSScrollView) {
            let shows = scroll.contentView.bounds.height
            guard shows > 0, scroll.documentView?.frame.height ?? 0 > 0 else { return }
            let over = Int((max(0, Keeper.room(scroll)) / Scale.textLine).rounded(.up))
            let now = [over, max(1, Int(shows / Scale.textLine))]
            if now != told {
                told = now
                fits(now[0], now[1])
            }
        }

        func scrolled(_ scroll: NSScrollView) {
            waiting?.cancel()
            let settle = DispatchWorkItem { [weak self, weak scroll] in
                guard let self, let scroll, last > 0 else { return }
                let room = Keeper.room(scroll)
                guard room > 0 else { return }
                let now = Int((scroll.contentView.bounds.minY / room * CGFloat(last)).rounded())
                let by = min(max(now, 0), last) - top
                if by != 0 {
                    top += by
                    moved(by)
                }
            }
            waiting = settle
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12, execute: settle)
        }

        static func room(_ scroll: NSScrollView) -> CGFloat {
            (scroll.documentView?.frame.height ?? 0) - scroll.contentView.bounds.height
        }
    }

    final class Flipped: NSClipView {
        override var isFlipped: Bool { true }
    }

    func makeCoordinator() -> Keeper { Keeper() }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.contentView = Flipped()
        scroll.drawsBackground = false
        // The window's title bar is no inset of its own.
        scroll.automaticallyAdjustsContentInsets = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let document = NSHostingView(rootView: content())
        document.sizingOptions = [.intrinsicContentSize]
        document.safeAreaRegions = []
        document.translatesAutoresizingMaskIntoConstraints = false
        scroll.documentView = document
        let clip = scroll.contentView
        NSLayoutConstraint.activate([
            document.topAnchor.constraint(equalTo: clip.topAnchor),
            document.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
        ])
        clip.postsBoundsChangedNotifications = true
        let keeper = context.coordinator
        document.postsFrameChangedNotifications = true
        clip.postsFrameChangedNotifications = true
        let watch = { (name: NSNotification.Name, view: NSView, act: @escaping (Keeper, NSScrollView) -> Void) in
            NotificationCenter.default.addObserver(forName: name, object: view, queue: .main) {
                [weak keeper, weak scroll] _ in
                if let keeper, let scroll { act(keeper, scroll) }
            }
        }
        keeper.observers = [
            watch(NSView.boundsDidChangeNotification, clip) { $0.scrolled($1) },
            watch(NSView.frameDidChangeNotification, clip) { $0.laidOut($1) },
            watch(NSView.frameDidChangeNotification, document) { $0.laidOut($1) },
        ]
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        (scroll.documentView as? NSHostingView<Content>)?.rootView = content()
        let keeper = context.coordinator
        (keeper.last, keeper.moved, keeper.fits) = (last, moved, fits)
        guard top != keeper.top else { return }
        keeper.top = top
        DispatchQueue.main.async {
            let at = last > 0 ? CGFloat(top) / CGFloat(last) * max(0, Keeper.room(scroll)) : 0
            scroll.contentView.scroll(to: NSPoint(x: 0, y: at))
            scroll.reflectScrolledClipView(scroll.contentView)
        }
    }
}
