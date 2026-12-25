import SwiftUI
import SwitchboardKit

/// A notification of the Inbox, as Mail lists a message (board 263).
struct InboxRowView: View {
    let row: MissionControl.Row
    let inbox: MissionControl.InboxRow
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            // The Inbox holds only what is unread.
            Circle().fill(Color.accentColor).frame(width: 8, height: 8).padding(.top, 6)
                .accessibilityLabel("Unread")
            Face(name: inbox.news.by, size: 30)
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline) {
                    Text(inbox.news.by).fontWeight(.bold)
                    Spacer(minLength: 8)
                    Text(row.right).font(.system(size: 11)).monospacedDigit().foregroundStyle(.secondary)
                }
                Text(row.title)
                ForEach(row.under, id: \.self) { line in
                    Text(line).font(.system(size: 12)).foregroundStyle(.secondary)
                }
            }
            .lineLimit(1)
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .background(
            isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 8))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: 8))
        .overlay(alignment: .bottom) { if !isChosen { Divider() } }
    }
}

/// The chosen notification's ticket beside the list, as the app's own view of
/// a tab's ticket draws it (board 252), started at the comment that is new.
struct InboxTicketPane: View {
    @Environment(\.look) private var look
    @Environment(\.openURL) private var openURL
    let inbox: MissionControl.InboxRow
    let reply: Core.Reply?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let pictures: Pictures
    let act: (MissionControlView.Act) -> Void

    /// The least width the facts go beside the conversation at.
    private static let wide = 600.0
    private static let factsWidth = 216.0

    var body: some View {
        Group {
            if case .ticket(let whole) = reply {
                let page = WorkPage(whole, for: inbox, now: .now)
                GeometryReader { room in
                    let isWide = room.size.width >= Self.wide
                    HStack(spacing: 0) {
                        conversation(page, of: whole, isWide: isWide, width: room.size.width - (isWide ? Self.factsWidth + 1 : 0))
                        if isWide {
                            Rectangle().fill(.separator).frame(width: 1)
                            ScrollView {
                                WorkPageFacts(page: page, chosen: nil, isPaired: false, open: open)
                                    .padding(.horizontal, 16).padding(.vertical, 18)
                            }
                            .frame(width: Self.factsWidth)
                        }
                    }
                }
            } else {
                Text(words).foregroundStyle(.secondary).textSelection(.enabled).padding(20)
            }
        }
        .font(.system(size: 13)).foregroundStyle(look.text)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
        .onRightClick { act(.itemMenu) }
    }

    private func conversation(_ page: WorkPage, of whole: Core.WholeTicket, isWide: Bool, width: Double) -> some View {
        ScrolledText(
            top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
            fits: { act(.fits(last: $0, rows: $1)) }
        ) {
            VStack(alignment: .leading, spacing: 10) {
                if page.missing == nil, page.read.reading || page.read.failed != nil {
                    Text(page.readLine(.now)).foregroundStyle(look.dim).help(page.read.failed ?? "")
                }
                if let new = page.new, whole.lacks(new), !whole.isBehind(inbox) {
                    Text("Its new comment isn't among those read here: open the ticket in Linear.")
                        .foregroundStyle(look.dim)
                }
                WorkPageColumn(
                    page: page, chosen: nil, isWide: isWide, isPaired: true, diagrams: [], pictures: pictures,
                    menu: nil, open: open, foundNew: { act(.startAt($0)) })
            }
            .font(.system(size: 13)).foregroundStyle(look.text)
            // A hosting view of its own, which takes none of these.
            .environment(\.look, look).environment(\.openURL, openURL)
            .padding(.horizontal, 20).padding(.vertical, 18)
            .frame(width: width, alignment: .topLeading)
            .coordinateSpace(name: WorkPageColumn.space)
        }
        .frame(width: width)
    }

    private func open(_ row: WorkPage.Row) {
        // Its menu starts with going there.
        if row.id == WorkPage.tab { return act(.itemMenu) }
        if let url = row.url.flatMap(WebLink.url) { act(.open(url)) }
    }

    private var words: String {
        if case .refused(let why) = reply { why } else { "Loading…" }
    }
}
