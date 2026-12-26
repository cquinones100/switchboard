import SwiftUI
import SwitchboardKit

/// Mission control's PRs (board 270): a column for each place a PR stands, and
/// under them the ones merged this week.
struct PrsBoardView<Mouse: ViewModifier>: View {
    let board: PrsBoard
    let chosen: String?
    /// How wide the room for it is.
    let room: Double
    let mouse: (String) -> Mouse

    var body: some View {
        let count = Double(board.columns.count)
        let column = max(118, (room - Scale.gap * (count - 1)) / count)
        VStack(alignment: .leading, spacing: Scale.pad) {
            HStack(alignment: .top, spacing: Scale.gap) {
                ForEach(board.columns, id: \.place) { one in
                    VStack(alignment: .leading, spacing: Scale.gap) {
                        Heading(title: one.place.title, count: one.cards.count)
                            .font(.system(size: Scale.text)).foregroundStyle(one.place.color)
                        ForEach(one.cards) { card($0, isPast: false) }
                    }
                    .frame(width: column)
                }
            }
            if !board.merged.isEmpty {
                VStack(alignment: .leading, spacing: Scale.space) {
                    Heading(title: Core.PrColumn.merged.title, count: board.merged.count)
                        .font(.system(size: Scale.small)).foregroundStyle(.secondary)
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 140), spacing: Scale.gap, alignment: .top)], spacing: Scale.gap
                    ) {
                        ForEach(board.merged) { card($0, isPast: true) }
                    }
                }
                .frame(width: column * count + Scale.gap * (count - 1))
            }
        }
    }

    private func card(_ card: PrsBoard.Card, isPast: Bool) -> some View {
        PrCardView(card: card, isPast: isPast).modifier(Ring(isOn: card.id == chosen, radius: Scale.corner))
            .modifier(mouse(card.id))
    }
}

private struct Heading: View {
    let title: String
    let count: Int

    var body: some View {
        HStack {
            Text(title).fontWeight(.semibold).lineLimit(1)
            Spacer(minLength: Scale.lead)
            Text("\(count)").fontWeight(.medium)
        }
        .padding(.horizontal, Scale.space)
    }
}

private struct PrCardView: View {
    let card: PrsBoard.Card
    let isPast: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.lead) {
            HStack {
                Text(card.name).fontWeight(isPast ? .regular : .semibold)
                    .foregroundStyle(isPast ? AnyShapeStyle(.secondary) : AnyShapeStyle(Color(nsColor: .systemBlue)))
                Spacer(minLength: Scale.space)
                if !isPast {
                    let mark = card.checks.mark
                    Text(mark.sign).fontWeight(.bold).foregroundStyle(mark.color).accessibilityLabel(mark.says)
                }
            }
            .font(.system(size: Scale.small))
            Text(card.title).fontWeight(.semibold).foregroundStyle(.primary).lineLimit(isPast ? 1 : 3)
                .fixedSize(horizontal: false, vertical: true).help(card.title)
            line(card.about)
            if let foot = card.foot { line(foot).foregroundStyle(card.footState?.color ?? .secondary) }
        }
        .font(.system(size: Scale.text)).foregroundStyle(.secondary)
        .padding(Scale.cardPad)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
        .opacity(isPast ? 0.72 : 1)
    }

    private func line(_ words: String) -> some View {
        Text(words.withMacKeys).lineLimit(1).help(words.withMacKeys)
    }
}

extension Core.PrColumn {
    fileprivate var color: Color {
        switch self {
        case .inReview: Color(nsColor: .systemBlue)
        case .changesAsked: Color(nsColor: .systemRed)
        case .approved: Color(nsColor: .systemGreen)
        case .landing: Color(nsColor: .systemPurple)
        case .draft, .merged: .secondary
        }
    }
}

extension Core.CheckState? {
    fileprivate var mark: (sign: String, color: Color, says: String) {
        switch self {
        case .passed: ("✓", Core.ItemState.passed.color, "Checks passed")
        case .failed: ("✗", Core.ItemState.failed.color, "Checks failed")
        case .running: ("●", Color(nsColor: .systemOrange), "Checks running")
        case nil: ("○", .secondary, "No checks")
        }
    }
}

/// The chosen PR beside the board.
struct PrPane: View {
    @Environment(\.look) private var look
    @Environment(\.openURL) private var openURL
    /// None until it has come, with what is said in its place.
    let page: WorkPage?
    let words: String
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let pictures: Pictures
    /// What a right click opens.
    var menu = MissionControlView.Act.itemMenu
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        Group {
            if let page {
                GeometryReader { room in
                    ScrolledText(
                        top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                        fits: { act(.fits(last: $0, rows: $1)) }
                    ) {
                        VStack(alignment: .leading, spacing: Scale.pad) {
                            if page.missing == nil, page.read.reading || page.read.failed != nil {
                                Text(page.readLine(.now)).foregroundStyle(look.dim).help(page.read.failed ?? "")
                            }
                            WorkPageColumn(
                                page: page, chosen: nil, isWide: false, isPaired: false, diagrams: [],
                                pictures: pictures, menu: nil,
                                open: { if let url = $0.url.flatMap(WebLink.url) { act(.open(url)) } })
                        }
                        .font(.system(size: Scale.text)).foregroundStyle(look.text)
                        // A hosting view of its own, which takes none of these.
                        .environment(\.look, look).environment(\.openURL, openURL)
                        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                        .frame(width: room.size.width, alignment: .topLeading)
                    }
                }
            } else {
                Text(words).foregroundStyle(.secondary).textSelection(.enabled).padding(Scale.wide)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
        .onRightClick { act(menu) }
    }
}
