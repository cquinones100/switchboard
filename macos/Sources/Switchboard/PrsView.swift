import SwiftUI
import SwitchboardKit

/// Between two cards, or two columns.
private let gap = 10.0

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
        let column = max(118, (room - gap * (count - 1)) / count)
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .top, spacing: gap) {
                ForEach(board.columns, id: \.place) { one in
                    VStack(alignment: .leading, spacing: gap) {
                        Heading(title: one.place.title, count: one.cards.count)
                            .font(.system(size: 12)).foregroundStyle(one.place.color)
                        ForEach(one.cards) { card($0, isPast: false) }
                    }
                    .frame(width: column)
                }
            }
            if !board.merged.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Heading(title: Core.PrColumn.merged.title, count: board.merged.count)
                        .font(.system(size: 11)).foregroundStyle(.secondary)
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 140), spacing: gap, alignment: .top)], spacing: gap
                    ) {
                        ForEach(board.merged) { card($0, isPast: true) }
                    }
                }
                .frame(width: column * count + gap * (count - 1))
            }
        }
    }

    private func card(_ card: PrsBoard.Card, isPast: Bool) -> some View {
        PrCardView(card: card, isPast: isPast).modifier(Ring(isOn: card.id == chosen, radius: 10))
            .modifier(mouse(card.id))
    }
}

private struct Heading: View {
    let title: String
    let count: Int

    var body: some View {
        HStack {
            Text(title).fontWeight(.semibold).lineLimit(1)
            Spacer(minLength: 4)
            Text("\(count)").fontWeight(.medium)
        }
        .padding(.horizontal, 4)
    }
}

private struct PrCardView: View {
    let card: PrsBoard.Card
    let isPast: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(card.name).fontWeight(isPast ? .regular : .semibold)
                    .foregroundStyle(isPast ? AnyShapeStyle(.secondary) : AnyShapeStyle(Color(nsColor: .systemBlue)))
                Spacer(minLength: 6)
                if !isPast {
                    let mark = card.checks.mark
                    Text(mark.sign).fontWeight(.bold).foregroundStyle(mark.color).accessibilityLabel(mark.says)
                }
            }
            .font(.system(size: 11))
            Text(card.title).fontWeight(.semibold).foregroundStyle(.primary).lineLimit(isPast ? 1 : 3)
                .fixedSize(horizontal: false, vertical: true).help(card.title)
            line(card.about)
            if let foot = card.foot { line(foot).foregroundStyle(card.footState?.color ?? .secondary) }
        }
        .font(.system(size: 12)).foregroundStyle(.secondary)
        .padding(.horizontal, 11).padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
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
                        VStack(alignment: .leading, spacing: 10) {
                            if page.missing == nil, page.read.reading || page.read.failed != nil {
                                Text(page.readLine(.now)).foregroundStyle(look.dim).help(page.read.failed ?? "")
                            }
                            WorkPageColumn(
                                page: page, chosen: nil, isWide: false, isPaired: false, diagrams: [],
                                pictures: pictures, menu: nil,
                                open: { if let url = $0.url.flatMap(WebLink.url) { act(.open(url)) } })
                        }
                        .font(.system(size: 13)).foregroundStyle(look.text)
                        // A hosting view of its own, which takes none of these.
                        .environment(\.look, look).environment(\.openURL, openURL)
                        .padding(.horizontal, 20).padding(.vertical, 18)
                        .frame(width: room.size.width, alignment: .topLeading)
                    }
                }
            } else {
                Text(words).foregroundStyle(.secondary).textSelection(.enabled).padding(20)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
        .onRightClick { act(menu) }
    }
}
