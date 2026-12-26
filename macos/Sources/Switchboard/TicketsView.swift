import SwiftUI
import SwitchboardKit

/// Mission control's Tickets (board 255): a column for each place a ticket
/// stands, and under them the ones closed this week.
struct TicketsBoardView<Mouse: ViewModifier>: View {
    let board: TicketsBoard
    let chosen: String?
    /// How wide the room for it is.
    let room: Double
    let mouse: (String) -> Mouse

    var body: some View {
        let count = Double(board.columns.count)
        let column = max(132, (room - Scale.gap * (count - 1)) / count)
        let whole = column * count + Scale.gap * (count - 1)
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
            if !board.closed.isEmpty {
                VStack(alignment: .leading, spacing: Scale.space) {
                    Heading(title: Core.TicketColumn.closed.title, count: board.closed.count)
                        .font(.system(size: Scale.small)).foregroundStyle(.secondary)
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 170), spacing: Scale.gap, alignment: .top)],
                        spacing: Scale.gap
                    ) {
                        ForEach(board.closed) { card($0, isPast: true) }
                    }
                }
                .frame(width: whole)
            }
        }
    }

    private func card(_ card: TicketsBoard.Card, isPast: Bool) -> some View {
        TicketCardView(card: card, isPast: isPast).modifier(Ring(isOn: card.id == chosen, radius: Scale.corner))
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

private struct TicketCardView: View {
    let card: TicketsBoard.Card
    let isPast: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.lead) {
            HStack {
                Text(card.ticket).lineLimit(1)
                Spacer(minLength: Scale.space)
                if let priority = card.priority, !isPast {
                    Text(priority.marks).fontWeight(.bold).foregroundStyle(priority.color)
                        .accessibilityLabel("\(priority.rawValue) priority")
                }
            }
            .font(.system(size: Scale.small))
            Text(card.title).fontWeight(.semibold).foregroundStyle(.primary).lineLimit(isPast ? 1 : 3)
                .fixedSize(horizontal: false, vertical: true).help(card.title)
            HStack(spacing: Scale.space) {
                if let assignee = card.assignee, !isPast { Face(name: assignee, size: Scale.pill).help(assignee) }
                foot.lineLimit(1)
            }
            .padding(.top, isPast ? 0 : Scale.track)
        }
        .font(.system(size: Scale.text)).foregroundStyle(.secondary)
        .padding(Scale.cardPad)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
        .opacity(isPast ? 0.72 : 1)
    }

    private var foot: Text {
        switch card.foot {
        case .none: Text("No tab")
        case .tab(let number, let words, let state):
            Text("\(number < 10 ? "M-\(number)".withMacKeys : "Tab \(number)") \(words)")
                .foregroundStyle(state == .working ? Color(nsColor: .systemBlue) : state.color)
        case .pr(let name, let state):
            Text(name) + Text(state.mark.map { " \($0)" } ?? "").foregroundStyle(state.color)
        case .done(let age): Text("\(age) ago")
        case .closed(let how, let age): Text([how, age].compactMap { $0 }.joined(separator: ", "))
        }
    }
}

extension Core.TicketColumn {
    fileprivate var color: Color {
        switch self {
        case .inProgress: Color(nsColor: .systemOrange)
        case .inReview: Color(nsColor: .systemBlue)
        case .done: Color(nsColor: .systemGreen)
        case .todo, .closed: .secondary
        }
    }
}

extension Core.TicketPriority {
    /// None for a low one, as in a terminal.
    fileprivate var marks: String {
        switch self {
        case .urgent: "!!!"
        case .high: "!!"
        case .medium: "!"
        case .low: ""
        }
    }

    fileprivate var color: Color {
        switch self {
        case .urgent: Color(nsColor: .systemRed)
        case .high: Color(nsColor: .systemOrange)
        case .medium, .low: .secondary
        }
    }
}

extension Core.ItemState {
    /// A PR's, after its number.
    fileprivate var mark: String? {
        switch self {
        case .passed: "✓"
        case .failed: "✗"
        case .needsYou, .working, .landing: "●"
        case .idle: nil
        }
    }
}

/// The chosen ticket beside the board, as the app's own view of a tab's ticket
/// draws it (board 252).
struct TicketPane: View {
    @Environment(\.look) private var look
    @Environment(\.openURL) private var openURL
    let reply: Core.Reply?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let pictures: Pictures
    let act: (MissionControlView.Act) -> Void
    /// Given anew each time it is made, so that how long ago it says goes on.
    var now = Date.now

    var body: some View {
        Group {
            if case .ticket(let whole) = reply {
                GeometryReader { room in
                    ScrolledText(
                        top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                        fits: { act(.fits(last: $0, rows: $1)) }
                    ) {
                        let page = WorkPage(whole, now: now)
                        VStack(alignment: .leading, spacing: Scale.pad) {
                            if page.missing == nil, page.read.reading || page.read.failed != nil {
                                Text(page.readLine(now)).foregroundStyle(look.dim).help(page.read.failed ?? "")
                            }
                            WorkPageColumn(
                                page: page, chosen: nil, isWide: false, isPaired: true,
                                diagrams: [], pictures: pictures, menu: nil,
                                open: { if let url = $0.url.flatMap(WebLink.url) { act(.open(url)) } }
                            )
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
        .onRightClick { act(.itemMenu) }
    }

    private var words: String {
        if case .refused(let why) = reply { why } else { "Loading…" }
    }
}
