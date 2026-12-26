import SwiftUI
import SwitchboardKit

/// Mission control's Autopilot (board 254): a column of cards for each place
/// an item stands, the skipped ones under them.
struct MissionAutopilotView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void
    private static let narrowest = 92.0

    var body: some View {
        let board = AutopilotBoard(listing.sections)
        let says = control.says(MissionControl.autopilot)
        let count = Double(board.columns.count)
        let narrowest = Self.narrowest * count + Scale.gap * (count - 1) + 2 * Scale.pad
        GeometryReader { room in
            let isCut = room.size.width < narrowest
            ScrollViewReader { scroll in
                ScrollView(isCut ? [.horizontal, .vertical] : .vertical) {
                    VStack(alignment: .leading, spacing: Scale.pad) {
                        // The bar's line has these last, where it is cut short.
                        ForEach(stops, id: \.self) {
                            Text($0).fontWeight(.medium).foregroundStyle(Core.ItemState.needsYou.color)
                                .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                        }
                        if let says {
                            Text(says.withMacKeys).foregroundStyle(.secondary).textSelection(.enabled)
                        }
                        if listing.sections.isEmpty, control.filter != nil {
                            Text("Nothing matches").foregroundStyle(.secondary)
                        } else if says == nil || !listing.sections.isEmpty {
                            columns(board)
                            if !board.skipped.isEmpty { skipped(board.skipped) }
                        }
                    }
                    .padding(Scale.pad)
                    .frame(width: isCut ? narrowest : nil)
                    .frame(maxWidth: .infinity, minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(MissionControl.autopilot)) })
                }
                .onChange(of: listing.chosen?.id, initial: true) { _, now in
                    if let now { scroll.scrollTo(now) }
                }
            }
            .onChange(of: max(1, Int(room.size.height / (Scale.card + Scale.tab))), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private var stops: [String] {
        guard case .autopilot(let run?) = control.parts.views[MissionControl.autopilot]?.holds else { return [] }
        return run.stops
    }

    private func columns(_ board: AutopilotBoard) -> some View {
        HStack(alignment: .top, spacing: Scale.gap) {
            ForEach(board.columns) { column in
                VStack(alignment: .leading, spacing: Scale.gap) {
                    HStack {
                        Text(column.title).fontWeight(.semibold).lineLimit(1)
                        Spacer(minLength: Scale.space)
                        Text("\(column.rows.count)").fontWeight(.medium)
                    }
                    .font(.system(size: Scale.text)).foregroundStyle(column.state.color).padding(.horizontal, Scale.space)
                    ForEach(column.rows) { row in
                        AutopilotCard(row: row, isChosen: isChosen(row)) { act(.blocker(row: row.id, at: $0)) }
                            .modifier(mouse(row))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .top)
            }
        }
    }

    private func skipped(_ rows: [MissionControl.Row]) -> some View {
        VStack(alignment: .leading, spacing: Scale.space) {
            HStack {
                Text("Skipped")
                Spacer(minLength: Scale.space)
                Text("\(rows.count)").fontWeight(.medium)
            }
            .font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary).padding(.horizontal, Scale.space)
            VStack(spacing: 0) {
                ForEach(rows) { row in
                    HStack(spacing: Scale.space) {
                        Text(row.title).lineLimit(1)
                        Spacer(minLength: Scale.space)
                        Text(row.card?.says.joined(separator: " · ") ?? "").foregroundStyle(.secondary).lineLimit(1)
                    }
                    .font(.system(size: Scale.text)).padding(.horizontal, Scale.pad).frame(height: Scale.row)
                    .modifier(Ring(isOn: isChosen(row), radius: Scale.round)).modifier(mouse(row))
                }
            }
            .padding(.vertical, Scale.lead).modifier(CardLook(isChosen: false))
        }
    }

    private func isChosen(_ row: MissionControl.Row) -> Bool { listing.chosen?.id == row.id }

    private func mouse(_ row: MissionControl.Row) -> ItemMouse {
        ItemMouse(
            id: row.id, isChosen: isChosen(row),
            press: { act(.press(row: row.id, in: MissionControl.autopilot)) },
            menu: { act(.rowMenu(row: row.id, in: MissionControl.autopilot)) })
    }
}

private struct AutopilotCard: View {
    let row: MissionControl.Row
    let isChosen: Bool
    /// Goes to an item it waits on, by its place among them.
    let follow: (Int) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.lead) {
            if let card = row.card {
                HStack(spacing: Scale.space) {
                    Text(name(card)).foregroundStyle(color(card.state)).layoutPriority(1)
                    Spacer(minLength: 0)
                    TimelineView(.periodic(from: .now, by: 60)) { now in
                        // Left out, not cut, where a narrow card has no room.
                        ViewThatFits {
                            Text(card.took(by: now.date) ?? "").foregroundStyle(.tertiary).monospacedDigit()
                            Color.clear.frame(width: 0, height: 0)
                        }
                    }
                }
                .font(.system(size: Scale.small)).lineLimit(1)
                Text(row.title).fontWeight(.semibold).foregroundStyle(.primary).lineLimit(4)
                if let about = card.about { Text(about) }
                ForEach(Array(card.says.enumerated()), id: \.offset) { _, line in Text(line).lineLimit(3) }
                ForEach(Array(card.after.enumerated()), id: \.offset) { at, on in
                    Text("After \(on.title)").lineLimit(2)
                        .padding(.vertical, Scale.track).contentShape(Rectangle()).lit()
                        .onClick { follow(at) }.accessibilityAddTraits(.isLink)
                        // Pressed a little past its words, which take no more room.
                        .padding(.vertical, -Scale.track)
                }
                if card.more > 0 { Text("and \(card.more) more") }
                if let progress = card.progress { bar(progress, color(card.state)) }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .font(.system(size: Scale.text)).foregroundStyle(.secondary)
        .padding(Scale.cardPad)
        .frame(maxWidth: .infinity, alignment: .leading)
        .modifier(CardLook(isChosen: isChosen))
    }

    private func name(_ card: AutopilotBoard.Card) -> String {
        guard let number = card.number else { return card.name }
        return number < 10 ? "M-\(number)".withMacKeys : "Tab \(number)"
    }

    private func color(_ state: Core.ItemState) -> Color {
        state == .working ? Color(nsColor: .systemBlue) : state.color
    }

    private func bar(_ progress: Double, _ color: Color) -> some View {
        GeometryReader { room in
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                Capsule().fill(color).frame(width: room.size.width * min(max(progress, 0), 1))
            }
        }
        .frame(height: Scale.meter).padding(.top, Scale.lead)
        .accessibilityElement().accessibilityLabel("\(Int((progress * 100).rounded()))% done")
    }
}

private struct CardLook: ViewModifier {
    let isChosen: Bool

    func body(content: Content) -> some View {
        content
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
            .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
            .modifier(Ring(isOn: isChosen, radius: Scale.corner))
    }
}

/// The chosen item's web page, whose keys and mouse are its own.
struct PageBeside: NSViewRepresentable {
    let page: PageView
    /// It is in the window, and can have the keys.
    let placed: () -> Void

    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) {
        if page.superview === view { return }
        view.subviews.forEach { $0.removeFromSuperview() }
        page.frame = view.bounds
        page.autoresizingMask = [.width, .height]
        view.addSubview(page)
        DispatchQueue.main.async(execute: placed)
    }
}
