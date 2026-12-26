import SwiftUI
import SwitchboardKit

/// What a PR's or a ticket's page says, down one column: its title, the
/// conversation, and where there is no room beside them its facts.
struct WorkPageColumn: View {
    @Environment(\.look) private var look
    @Environment(\.sought) private var sought
    let page: WorkPage
    let chosen: String?
    let isWide: Bool
    /// Whether the fields go two to a line.
    let isPaired: Bool
    let diagrams: [Mission.Diagram]
    let pictures: Pictures
    /// Opens a card's; none where no card is chosen.
    let menu: ((String) -> Void)?
    /// What a click on a row with an address does.
    let open: (WorkPage.Row) -> Void
    /// Told the line the new comment starts at, down `space`.
    var foundNew: (Int) -> Void = { _ in }

    static let space = "the page"

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.wide) {
            head
            if let missing = page.missing { Text(missing).foregroundStyle(look.dim) }
            if let text = page.text {
                MarkdownView(text: text, diagrams: diagrams, pictures: pictures, place: WorkPage.description)
            }
            ForEach(page.cards) { card($0).id($0.id) }
            if let left = page.left { Text(left).foregroundStyle(look.dim) }
            ForEach(page.under) { WorkPagePart(part: $0, chosen: chosen, isPaired: false, open: open) }
            if !isWide { WorkPageFacts(page: page, chosen: chosen, isPaired: isPaired, open: open) }
        }
    }

    private var head: some View {
        VStack(alignment: .leading, spacing: Scale.lead) {
            Text(AttributedString(page.title).marking(sought, in: look)).font(.system(size: Scale.title, weight: .bold))
                .textSelection(.enabled).id(WorkPage.top)
            HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
                LinkedText((try? AttributedString(markdown: page.line)) ?? AttributedString(page.line))
                    .foregroundStyle(look.dim)
                if let lines = page.lines {
                    Text("·").foregroundStyle(look.dim)
                    Changed(added: lines.added, removed: lines.removed)
                }
            }
            if !page.chips.isEmpty {
                HStack(spacing: Scale.space) {
                    ForEach(Array(page.chips.enumerated()), id: \.offset) { _, one in ToneChip(words: one.words, tone: one.tone) }
                    Text(page.why).foregroundStyle(look.dim)
                }
                .padding(.top, Scale.space)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.bottom, Scale.lead)
    }

    private func card(_ card: WorkPage.Card) -> some View {
        let isChosen = card.id == chosen
        let isNew = page.new == card.id
        return VStack(alignment: .leading, spacing: Scale.space) {
            HStack(spacing: Scale.space) {
                by(card.name, card.said)
                if card.isAuthor { ToneChip(words: "Author", tone: .plain) }
                if card.isBot { ToneChip(words: "Bot", tone: .dim) }
                Spacer(minLength: 0)
                if isNew { NewChip() }
                if let menu {
                    Button { menu(card.id) } label: {
                        Text(isChosen ? "↩" : "•••").font(.system(size: Scale.small)).foregroundStyle(look.dim)
                            .frame(width: Scale.field, height: Scale.button)
                    }
                    .buttonStyle(Bare()).focusable(false).lit().accessibilityLabel("What to do with it")
                }
            }
            if let code = card.code {
                Text(code).font(.system(size: Scale.small, design: .monospaced)).lineLimit(1)
                    .foregroundStyle(code.hasPrefix("+") ? look.green : code.hasPrefix("-") ? look.red : look.text)
                    .padding(.horizontal, Scale.pad).padding(.vertical, Scale.space)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(look.window, in: RoundedRectangle(cornerRadius: Scale.round))
            }
            MarkdownView(text: card.text, diagrams: diagrams, pictures: pictures, place: card.id)
            if card.earlier > 0 {
                Text(card.earlier == 1 ? "1 earlier reply" : "\(card.earlier) earlier replies")
                    .foregroundStyle(look.dim)
            }
            ForEach(Array(card.replies.enumerated()), id: \.offset) { at, one in reply(one, place: "\(card.id)/\(at)") }
        }
        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad)
        .background(look.card)
        .overlay(alignment: .leading) { if isNew { Rectangle().fill(look.ring).frame(width: 3) } }
        .clipShape(RoundedRectangle(cornerRadius: Scale.corner))
        .background { if isNew { place } }
        .overlay {
            RoundedRectangle(cornerRadius: Scale.corner)
                .strokeBorder(isChosen ? look.accent : look.line, lineWidth: isChosen ? 2 : 0.5)
        }
        .modifier(CardMenu(id: card.id, menu: menu))
    }

    private func reply(_ reply: WorkPage.Reply, place at: String) -> some View {
        let isNew = reply.id != nil && reply.id == page.new
        return VStack(alignment: .leading, spacing: Scale.space) {
            HStack(spacing: Scale.space) {
                by(reply.name, reply.said)
                if reply.isBot { ToneChip(words: "Bot", tone: .dim) }
                if isNew {
                    Spacer(minLength: 0)
                    NewChip()
                }
            }
            MarkdownView(text: reply.text, diagrams: diagrams, pictures: pictures, place: at)
        }
        .padding(.leading, Scale.pad)
        .overlay(alignment: .leading) { Rectangle().fill(isNew ? look.ring : look.line).frame(width: 2) }
        .background { if isNew { place } }
    }

    /// Says where what it is behind starts.
    private var place: some View {
        GeometryReader { place in
            let line = Int(place.frame(in: .named(Self.space)).minY / Scale.textLine)
            Color.clear.onChange(of: line, initial: true) { foundNew(line) }
        }
    }

    @ViewBuilder private func by(_ name: String, _ said: String) -> some View {
        Face(name: name, size: Scale.button)
        Text(name).fontWeight(.semibold).lineLimit(1)
        Text(said).foregroundStyle(look.dim).lineLimit(1).truncationMode(.middle)
    }
}

private struct CardMenu: ViewModifier {
    let id: String
    let menu: ((String) -> Void)?

    func body(content: Content) -> some View {
        if let menu { content.onRightClick { menu(id) } } else { content }
    }
}

/// The facts beside or under the conversation.
struct WorkPageFacts: View {
    let page: WorkPage
    let chosen: String?
    let isPaired: Bool
    let open: (WorkPage.Row) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.wide) {
            ForEach(page.facts) { part in
                // Only its fields, which have no title over them, are short.
                WorkPagePart(part: part, chosen: chosen, isPaired: isPaired && part.title.isEmpty, open: open)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct WorkPagePart: View {
    @Environment(\.look) private var look
    @Environment(\.sought) private var sought
    let part: WorkPage.Part
    let chosen: String?
    let isPaired: Bool
    let open: (WorkPage.Row) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !part.title.isEmpty {
                HStack {
                    Text(part.title).fontWeight(.semibold)
                    Spacer(minLength: 0)
                    Text(part.count.withMacKeys).fontWeight(.medium)
                }
                .font(.system(size: Scale.small)).foregroundStyle(look.dim).padding(.bottom, Scale.space)
            }
            ForEach(Array(part.groups.enumerated()), id: \.offset) { _, group in
                if !group.title.isEmpty {
                    Text(group.title).font(.system(size: Scale.small)).foregroundStyle(look.dim).padding(.top, Scale.lead)
                }
                if isPaired {
                    let columns = [GridItem(.flexible(), spacing: Scale.wide), GridItem(.flexible())]
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 0) {
                        ForEach(group.rows) { row($0).id($0.id) }
                    }
                } else {
                    ForEach(group.rows) { row($0).id($0.id) }
                }
            }
            if let more = part.more { Text(more).foregroundStyle(look.dim).frame(height: Scale.row) }
        }
        .font(.system(size: Scale.plain))
    }

    @ViewBuilder private func row(_ row: WorkPage.Row) -> some View {
        if row.url != nil || row.id == WorkPage.tab {
            Button { open(row) } label: { words(row) }
                .buttonStyle(Bare()).focusable(false).lit()
        } else {
            words(row)
        }
    }

    private func words(_ row: WorkPage.Row) -> some View {
        let isPath = if case .lines = row.end { true } else { false }
        return HStack(spacing: Scale.space) {
            switch row.lead {
            case .none: EmptyView()
            case .mark(let mark, let tone):
                Text(mark).fontWeight(.bold).foregroundStyle(look.color(tone)).frame(width: 12)
            case .face: Face(name: row.words, size: Scale.button)
            case .name(let name): Text(name).foregroundStyle(look.dim).frame(width: 66, alignment: .leading)
            }
            Text(AttributedString(row.words).marking(sought, in: look)).foregroundStyle(look.color(row.tone)).lineLimit(1)
                .truncationMode(isPath ? .middle : .tail).help(row.words)
            Spacer(minLength: 0)
            switch row.end {
            case .none: EmptyView()
            case .words(let words, let tone): Text(words).foregroundStyle(look.color(tone)).fixedSize()
            case .lines(let added, let removed): Changed(added: added, removed: removed)
            }
        }
        .frame(height: Scale.row).padding(.horizontal, Scale.lead)
        .background(row.id == chosen ? look.chosen : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
        .padding(.horizontal, -Scale.lead)
        .contentShape(Rectangle())
    }
}

private struct ToneChip: View {
    @Environment(\.look) private var look
    let words: String
    let tone: WorkPage.Tone

    var body: some View {
        Text(words).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(look.color(tone)).lineLimit(1)
            .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(look.chosen, in: Capsule())
    }
}

/// On the comment you were just told of.
private struct NewChip: View {
    @Environment(\.look) private var look

    var body: some View {
        Text("New").font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.white)
            .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(look.ring, in: Capsule())
    }
}

/// How many lines a change adds and removes.
private struct Changed: View {
    @Environment(\.look) private var look
    let added: Int
    let removed: Int

    var body: some View {
        HStack(spacing: Scale.space) {
            Text(verbatim: "+\(added)").foregroundStyle(look.green)
            Text(verbatim: "−\(removed)").foregroundStyle(look.red)
        }
        .fixedSize()
    }
}

/// Someone: their photo, or the first letter of their name on a color of
/// their own.
struct Face: View {
    let name: String
    let size: Double
    var photo: CGImage?

    private static let colors = [0x8E5BD0, 0xC0567A, 0x3F7FC4, 0x3D8F6A, 0xB0703A]

    var body: some View {
        Group {
            if let photo {
                Image(decorative: photo, scale: 1).resizable().scaledToFill()
            } else {
                let hex = Self.colors[name.unicodeScalars.reduce(0) { $0 + Int($1.value) } % Self.colors.count]
                let part = { (shift: Int) in Double(hex >> shift & 0xFF) / 255 }
                Text(name.prefix(1).uppercased()).font(.system(size: size / 2, weight: .bold))
                    .foregroundStyle(.white).frame(width: size, height: size)
                    .background(Color(.sRGB, red: part(16), green: part(8), blue: part(0)))
            }
        }
        .frame(width: size, height: size).clipShape(Circle())
        .accessibilityHidden(true)
    }
}

extension Look {
    fileprivate func color(_ tone: WorkPage.Tone) -> Color {
        switch tone {
        case .plain: text
        case .dim: dim
        case .good: green
        case .bad: red
        case .wait: yellow
        case .merged: purple
        }
    }
}
