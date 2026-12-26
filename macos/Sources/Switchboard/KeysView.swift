import SwiftUI
import SwitchboardKit

/// Mission control's Keys (board 268): the groups in a source list, the keys
/// of the one in front as a table, the chosen key beside, and under them the
/// keyboard, each key as deep as it was pressed this week.
struct KeysView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void

    private static let view = MissionControl.keys

    var body: some View {
        let board = KeysBoard(control, listing)
        GeometryReader { room in
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    GroupList(
                        headings: board.headings, choose: choose, menu: menu, viewMenu: { act(.viewMenu(Self.view)) }
                    )
                    .frame(width: 172)
                    Divider()
                    if let front = board.front {
                        table(front)
                        if let row = board.chosen, let key = row.key {
                            // Never more than the table keeps.
                            let width = min(control.besideWidth, Double(room.size.width - 172) / 2.0)
                            Edge(width: width, isAtRight: true) { act(.list($0)) }
                            KeyPane(
                                title: row.title, key: key, rank: board.rank, scroll: control.beside,
                                hasKeys: control.focus == .beside, act: act
                            )
                            .frame(width: width).id(row.id).onRightClick { act(.viewMenu(Self.view)) }
                        }
                    } else {
                        Text("Nothing matches").foregroundStyle(.secondary).padding(Scale.wide)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                            .background(RightClick { act(.viewMenu(Self.view)) })
                    }
                }
                if room.size.height > 420 {
                    Divider()
                    KeyboardView(
                        lines: board.keyboard, front: board.front?.title, chosen: board.chosen?.id, choose: choose,
                        menu: menu
                    )
                    .background(RightClick { act(.viewMenu(Self.view)) })
                }
            }
            .onChange(of: Double(room.size.width - 172) / 2.0, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    private func choose(_ row: String) { act(.choose(row: row, in: Self.view)) }

    private func menu(_ row: String) { act(.rowMenu(row: row, in: Self.view)) }

    private func table(_ section: MissionControl.Section) -> some View {
        GeometryReader { room in
            let columns = Columns(room.size.width - 2 * Scale.pad - Bar.width, keys: section.rows.compactMap(\.key))
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        columns.line(Text("Key"), Text("What It Does"), Text("Tags"), Text("Part"), Text("From"))
                            .font(.system(size: Scale.small, weight: .medium)).foregroundStyle(.secondary).frame(height: Scale.row)
                        Divider()
                        ForEach(Array(section.parts.enumerated()), id: \.offset) { _, part in
                            if let title = part.title {
                                HeadLine(title: title, right: "\(part.rows.count)").padding(.horizontal, Scale.pad)
                                    .padding(.bottom, Scale.lead).frame(height: Scale.head + Scale.space, alignment: .bottom)
                            }
                            ForEach(Array(part.rows.enumerated()), id: \.element.id) { at, row in
                                if let key = row.key { line(row, key, isStriped: at % 2 == 1, in: columns) }
                            }
                        }
                    }
                    .padding(.horizontal, Scale.pad).padding(.vertical, Scale.space).padding(.trailing, Bar.width)
                    .frame(minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(Self.view)) })
                }
                .onChange(of: listing.chosen?.id, initial: true) { _, now in
                    if let now { scroll.scrollTo(now) }
                }
            }
            .onChange(of: max(1, Int(room.size.height / Scale.row)), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private func line(
        _ row: MissionControl.Row, _ key: KeyRow, isStriped: Bool, in columns: Columns
    ) -> some View {
        let isChosen = listing.chosen?.id == row.id
        let fill: AnyShapeStyle =
            isChosen ? AnyShapeStyle(.quaternary) : isStriped ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear)
        return columns.line(
            HStack(spacing: Scale.lead) { ForEach(Array(key.caps.enumerated()), id: \.offset) { _, cap in CapView(cap: cap) } },
            Text(row.title.withMacKeys).help(row.title.withMacKeys),
            Text(key.tags).font(.system(size: Scale.small)).foregroundStyle(.secondary),
            Text(key.part).foregroundStyle(.secondary),
            Group {
                if key.key.yours { YoursChip() } else { Text(key.from).foregroundStyle(.secondary) }
            }
        )
        .font(.system(size: Scale.text)).frame(height: Scale.row)
        .background(fill, in: RoundedRectangle(cornerRadius: Scale.round))
        .modifier(Ring(isOn: isChosen, radius: Scale.round))
        .modifier(
            ItemMouse(
                id: row.id, isChosen: isChosen, press: { act(.press(row: row.id, in: Self.view)) },
                menu: { act(.rowMenu(row: row.id, in: Self.view)) }))
    }
}

/// The scroll bar a mouse brings, which is drawn over the rows' ends.
private enum Bar {
    static var width: Double {
        NSScroller.preferredScrollerStyle == .legacy
            ? NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy) : 0
    }
}

/// The table's columns: the keys as wide as the group's widest, the rest a
/// share each of what that leaves, the tags giving way first.
private struct Columns {
    private let keys: Double
    private let rest: Double
    private var hasTags: Bool { rest > 430 }

    init(_ width: Double, keys: [KeyRow]) {
        let width = max(0, width)
        let widest = keys.map { row in row.caps.reduce(2 * Scale.pad) { $0 + CapView.width(of: $1) + Scale.lead } }.max() ?? 0
        self.keys = min(max(widest, 90), width * 0.4)
        rest = width - self.keys
    }

    func line(
        _ key: some View, _ does: some View, _ tags: some View, _ part: some View, _ from: some View
    ) -> some View {
        HStack(spacing: 0) {
            cell(key, keys).clipped()
            cell(does, rest * (hasTags ? 0.5 : 0.62))
            if hasTags { cell(tags, rest * 0.2) }
            cell(part, rest * (hasTags ? 0.16 : 0.2))
            cell(from, rest * (hasTags ? 0.14 : 0.18))
        }
    }

    private func cell(_ content: some View, _ width: Double) -> some View {
        content.lineLimit(1).padding(.horizontal, Scale.pad).frame(width: width, alignment: .leading)
    }
}

private struct CapView: View {
    let cap: KeyRow.Cap
    var isLarge = false

    /// About as wide as it is drawn in the table.
    static func width(of cap: KeyRow.Cap) -> Double {
        let text = Double(cap.words.count) * 8.5
        return cap.isKey ? max(Scale.button, text + 2 * Scale.space) : text
    }

    var body: some View {
        if cap.isKey {
            Text(cap.words).font(.system(size: isLarge ? Scale.title : Scale.plain, weight: .medium)).fixedSize()
                .padding(.horizontal, isLarge ? Scale.pad : Scale.space)
                .frame(minWidth: isLarge ? Scale.tab : Scale.button, minHeight: isLarge ? Scale.top : Scale.pill)
                .background(
                    Color(nsColor: .controlColor).shadow(.drop(color: .black.opacity(0.35), radius: 0.5, y: 1)),
                    in: RoundedRectangle(cornerRadius: isLarge ? Scale.corner : Scale.round))
        } else {
            Text(cap.words).foregroundStyle(.secondary).fixedSize()
        }
    }
}

private struct YoursChip: View {
    var body: some View {
        Text("Yours").font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(Color.accentColor)
            .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(.quaternary, in: Capsule())
    }
}

private struct GroupList: View {
    let headings: [KeysBoard.Heading]
    let choose: (String) -> Void
    let menu: (String) -> Void
    let viewMenu: () -> Void

    var body: some View {
        let front = headings.flatMap(\.groups).first(where: \.isFront)?.id
        GeometryReader { room in
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(headings, id: \.title) { heading in
                            Text(heading.title).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary)
                                .padding(.horizontal, Scale.pad).frame(height: Scale.row).padding(.top, Scale.space)
                            ForEach(heading.groups) { row($0) }
                        }
                    }
                    .padding(.horizontal, Scale.pad).padding(.vertical, Scale.lead).padding(.trailing, Bar.width)
                    .frame(maxWidth: .infinity, minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick(act: viewMenu))
                }
                .onChange(of: front, initial: true) { _, now in now.map { scroll.scrollTo($0) } }
            }
        }
    }

    private func row(_ group: KeysBoard.Group) -> some View {
        HStack {
            Text(group.title).fontWeight(group.isFront ? .semibold : .regular).lineLimit(1)
            Spacer(minLength: Scale.space)
            Text("\(group.count)").font(.system(size: Scale.small)).foregroundStyle(.secondary)
        }
        .padding(.horizontal, Scale.pad).frame(height: Scale.row)
        .background(
            group.isFront ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: Scale.round))
        .contentShape(Rectangle()).lit().onClick { choose(group.id) }.onRightClick { menu(group.id) }
        .id(group.id)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(group.isFront ? [.isButton, .isSelected] : .isButton)
    }
}

private struct KeyboardView: View {
    /// None while the presses aren't counted.
    let lines: [[KeysBoard.Letter]]?
    let front: String?
    let chosen: String?
    let choose: (String) -> Void
    let menu: (String) -> Void
    /// How far each line of a keyboard starts from the first.
    private static let starts = [0.0, 12, 19, 34]

    var body: some View {
        HStack(spacing: Scale.wide) {
            if let lines {
                VStack(alignment: .leading, spacing: Scale.space) {
                    ForEach(Array(zip(Self.starts, lines).enumerated()), id: \.offset) { _, line in
                        HStack(spacing: Scale.lead) { ForEach(line.1, id: \.letter) { key($0) } }.padding(.leading, line.0)
                    }
                }
            }
            VStack(alignment: .leading, spacing: Scale.lead) {
                Text("\(KeyTable.current?.meta == .cmd ? "Command" : "Option") keys this week").fontWeight(.semibold)
                Text(words).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: 380, alignment: .leading)
        }
        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad).frame(maxWidth: .infinity, alignment: .leading)
    }

    private var words: String {
        guard lines != nil else {
            return "Turn on Suggestions from how you work in Settings to see how often you press each key. It counts on this computer only."
        }
        let deeper = "The deeper a key's color, the more you pressed it."
        return front.map { "\(deeper) Outlined, the keys of the group in front, \($0)." } ?? deeper
    }

    private func key(_ key: KeysBoard.Letter) -> some View {
        let isDeep = key.share > 0.4
        let fill =
            key.share > 0 ? AnyShapeStyle(Color.accentColor.opacity(0.25 + 0.75 * key.share)) : AnyShapeStyle(.quinary)
        return Text(String(key.letter)).font(.system(size: Scale.small))
            .foregroundStyle(isDeep ? AnyShapeStyle(.white) : AnyShapeStyle(.secondary))
            .frame(width: Scale.field, height: Scale.row)
            .background(fill, in: RoundedRectangle(cornerRadius: Scale.round))
            .overlay {
                if key.isOutlined { RoundedRectangle(cornerRadius: Scale.round).strokeBorder(.secondary) }
            }
            .contentShape(Rectangle()).lit().onTapGesture { key.row.map(choose) }
            .pointed(when: key.row != nil && key.row != chosen)
            .overlay { if let row = key.row { RightClick { menu(row) } } }
            .accessibilityAddTraits(key.row == nil ? [] : .isButton)
    }
}

/// The chosen key: what it does at length, its presses and where it is from.
private struct KeyPane: View {
    @Environment(\.look) private var look
    let title: String
    let key: KeyRow
    let rank: String?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void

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
            Flow {
                ForEach(Array(key.large.enumerated()), id: \.offset) { _, cap in CapView(cap: cap, isLarge: true) }
            }
            Text(title.withMacKeys).font(.system(size: Scale.title, weight: .semibold)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true).padding(.top, Scale.wide)
            if !about.isEmpty {
                Text(about.withMacKeys).foregroundStyle(.secondary).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, Scale.space)
            }
            if let pressed = key.key.pressed {
                part("This Week") {
                    fact("Pressed", pressed == 0 ? "Not once" : pressed == 1 ? "Once" : "\(pressed) times")
                    if let rank { fact("Rank", rank) }
                }
            }
            part("Where") {
                fact("Part", key.part)
                fact("From", key.isMacs ? "macOS" : key.key.yours ? "keys.json" : "The defaults")
                if !key.key.keys.isEmpty { fact("Terminal", key.key.keys) }
            }
        }
    }

    private var about: String {
        let only = key.key.only.map { "Only \($0) takes it." }
        return [key.key.about, only ?? ""].filter { !$0.isEmpty }.joined(separator: " ")
    }

    private func part(_ title: String, @ViewBuilder _ facts: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Scale.space) {
            HeadLine(title: title).padding(.bottom, Scale.lead)
            facts()
        }
        .padding(.top, Scale.wide)
    }

    private func fact(_ name: String, _ words: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(name).foregroundStyle(.secondary).frame(width: 73, alignment: .leading)
            Text(words).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
        }
    }
}
