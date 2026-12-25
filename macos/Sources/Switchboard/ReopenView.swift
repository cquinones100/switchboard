import SwiftUI
import SwitchboardKit

/// Mission control's Reopen view alone (board 257): its sections in a list,
/// the chosen one's rows in a table, and under it what reopening the chosen
/// row brings back, beside its last screen.
struct ReopenView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    /// The chosen closed tab's last screen, once it has come.
    let screen: Core.Reply?
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        let shelves = control.shelves(of: listing)
        let shelf = shelves.first(where: \.isChosen)
        HStack(spacing: 0) {
            ShelfList(shelves: shelves, act: act).frame(width: 196)
            Divider()
            VStack(spacing: 0) {
                if let shelf {
                    ReopenTable(
                        shelf: shelf, chosen: listing.chosen?.id, hasKeys: control.focus == .list, act: act)
                } else {
                    Text(control.filter == nil ? "Nothing here." : "Nothing matches").foregroundStyle(.secondary)
                        .padding(20).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
                if let row = listing.chosen, let reopens = row.reopens {
                    Divider()
                    BroughtBack(
                        row: row, reopens: reopens, showsMerged: control.listsMerged, screen: screen, act: act)
                }
            }
        }
        .background(RightClick { act(.viewMenu(control.front)) })
    }
}

private struct ShelfList: View {
    let shelves: [MissionControl.Shelf]
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(shelves, id: \.title) { shelf in
                HStack {
                    Text(shelf.title).fontWeight(.medium)
                    Spacer(minLength: 6)
                    Text("\(shelf.count)").font(.system(size: 12)).foregroundStyle(.secondary)
                }
                .padding(.horizontal, 10).frame(height: 32)
                .background(
                    shelf.isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
                    in: RoundedRectangle(cornerRadius: 8))
                .contentShape(Rectangle()).lit()
                .onTapGesture { act(.section(shelf.title)) }.pointed(when: !shelf.rows.isEmpty)
                .opacity(shelf.rows.isEmpty ? 0.5 : 1).allowsHitTesting(!shelf.rows.isEmpty)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(shelf.isChosen ? [.isButton, .isSelected] : .isButton)
            }
            Text("M-T reopens the last closed tab from anywhere.".withMacKeys)
                .font(.system(size: 11)).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true).padding(10)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10).padding(.vertical, 12)
    }
}

private struct ReopenTable: View {
    let shelf: MissionControl.Shelf
    let chosen: String?
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void

    private static let rowHeight = 46.0
    private static let headerHeight = 26.0

    var body: some View {
        let isOfTabs = shelf.rows.first?.reopens?.kind == .tab
        GeometryReader { room in
            VStack(spacing: 0) {
                Columns(width: room.size.width - 24) {
                    Text("Name")
                } place: {
                    Text("Where It Worked")
                } time: {
                    // Newest first, as the server lists them.
                    Text("\(isOfTabs ? "Closed" : "Last Used") \(Image(systemName: "chevron.down"))")
                }
                .font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary)
                .frame(height: Self.headerHeight)
                ScrollViewReader { scroll in
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(Array(shelf.rows.enumerated()), id: \.element.id) { at, row in
                                line(row, isOdd: at % 2 == 1, width: room.size.width - 24)
                            }
                        }
                    }
                    .onChange(of: chosen, initial: true) { _, now in
                        if let now { scroll.scrollTo(now) }
                    }
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .onChange(of: rows(in: room.size.height), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private func rows(in height: Double) -> Int { max(1, Int((height - Self.headerHeight - 12) / Self.rowHeight)) }

    private func line(_ row: MissionControl.Row, isOdd: Bool, width: Double) -> some View {
        let isChosen = row.id == chosen
        let fill: AnyShapeStyle =
            isChosen ? AnyShapeStyle(.quaternary) : isOdd ? AnyShapeStyle(.quinary) : AnyShapeStyle(.clear)
        return Columns(width: width) {
            VStack(alignment: .leading, spacing: 1) {
                Text(row.title).fontWeight(.medium)
                ForEach(row.under, id: \.self) { line in
                    Text(line).font(.system(size: 11)).foregroundStyle(.secondary)
                }
            }
        } place: {
            Text(row.reopens?.place ?? "").foregroundStyle(.secondary).truncationMode(.middle)
        } time: {
            Text(row.time.map { Core.past($0) } ?? "").foregroundStyle(.secondary).monospacedDigit()
        }
        .frame(height: Self.rowHeight)
        .background(fill, in: RoundedRectangle(cornerRadius: isChosen ? 8 : 0))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: 8))
        .modifier(
            ItemMouse(
                id: row.id, isChosen: isChosen,
                press: { act(.press(row: row.id, in: MissionControl.reopen)) },
                menu: { act(.rowMenu(row: row.id, in: MissionControl.reopen)) }))
    }
}

/// A row of the table, or its header, in the table's columns.
private struct Columns<Name: View, Place: View, Time: View>: View {
    let width: Double
    @ViewBuilder let name: Name
    @ViewBuilder let place: Place
    @ViewBuilder let time: Time

    var body: some View {
        let room = max(0, width - 20)
        HStack(spacing: 0) {
            name.padding(.trailing, 12).frame(width: room * 0.56, alignment: .leading)
            place.padding(.trailing, 12).frame(width: room * 0.28, alignment: .leading)
            time.frame(width: room * 0.16, alignment: .trailing)
        }
        .lineLimit(1).padding(.horizontal, 10)
    }
}

/// What reopening the chosen row brings back, and a closed tab's last screen.
private struct BroughtBack: View {
    let row: MissionControl.Row
    let reopens: Core.Reopens
    let showsMerged: Bool
    let screen: Core.Reply?
    let act: (MissionControlView.Act) -> Void

    private var button: String {
        switch reopens.kind {
        case .tab: "Reopen"
        case .session: "Resume"
        case .worktree, .mergedWorktree: "Open a Tab"
        case .mergedWorktrees: showsMerged ? "Hide Them" : "Show Them"
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 24) {
            VStack(alignment: .leading, spacing: 0) {
                Text(row.title).font(.system(size: 15, weight: .semibold)).lineLimit(2)
                Text(reopens.facts(closed: row.time)).foregroundStyle(.secondary).padding(.top, 3)
                    .fixedSize(horizontal: false, vertical: true)
                if !reopens.bringsBack.isEmpty {
                    Text("Brings back \(reopens.bringsBack).").font(.system(size: 12)).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true).padding(.top, 8)
                }
                Button { act(.usual) } label: {
                    Text(button).fontWeight(.medium).foregroundStyle(.white)
                        .padding(.horizontal, 16).frame(height: 28)
                        .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 7))
                }
                .buttonStyle(Bare()).focusable(false).lit().padding(.top, 12)
            }
            .frame(maxWidth: reopens.hasScreen ? 270 : .infinity, alignment: .leading)
            if reopens.hasScreen { LastScreen(reply: screen) }
        }
        .padding(.horizontal, 22).padding(.top, 14).padding(.bottom, 16)
        .frame(maxWidth: .infinity, minHeight: 166, alignment: .topLeading)
        .fixedSize(horizontal: false, vertical: true)
    }
}

private struct LastScreen: View {
    let reply: Core.Reply?

    /// As many of its lines as a terminal's pane shows.
    private static let shown = 8

    private var lines: [String] {
        if case .lastScreen(let lines) = reply { lines.suffix(Self.shown) } else { [] }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            if case .refused(let why) = reply {
                Text(why).foregroundStyle(.secondary)
            } else {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, line in Text(line).lineLimit(1) }
            }
        }
        .font(.system(size: 11, design: .monospaced)).textSelection(.enabled)
        .padding(14)
        .frame(maxWidth: .infinity, minHeight: 136, alignment: .topLeading)
        .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
        .accessibilityElement(children: .combine).accessibilityLabel("Its last screen")
    }
}
