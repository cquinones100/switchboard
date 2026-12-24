import SwiftUI
import SwitchboardKit

/// A tab's PR or its ticket: boards 251 and 252, and 253 where it is narrow.
struct WorkPageView: View {
    @Environment(\.look) private var look
    @ObservedObject var model: WorkModel
    let pictures: Pictures
    let change: ((inout WorkView) -> [WorkView.Do]) -> Void
    let `do`: (WorkView.Do) -> Void
    /// A card's or a row's, clicked.
    let click: (String) -> Void

    /// The least width the facts go beside the conversation at.
    private static let wide = 760.0
    private static let factsWidth = 264.0

    private var view: WorkView { model.view }

    var body: some View {
        // So "2 minutes ago" goes on being so.
        TimelineView(.everyMinute) { _ in
            GeometryReader { place in
                let page = view.page(at: .now)
                VStack(spacing: 0) {
                    bar(page)
                    Divider()
                    if let page {
                        read(page, isWide: place.size.width >= Self.wide)
                    } else {
                        Text(view.failure ?? "Reading…").foregroundStyle(look.dim)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    if let typing = view.typing { search(typing) }
                }
                .overlay(alignment: .topLeading) {
                    if let menu = view.menu { self.menu(menu, in: place.size) }
                }
            }
        }
        .font(.system(size: 13)).foregroundStyle(look.text)
        .background(look.window)
        .overlay {
            Rectangle().strokeBorder(look.accent, lineWidth: 2).opacity(model.hasKeys ? 1 : 0)
                .allowsHitTesting(false)
        }
        .environment(\.sought, view.sought)
        // Anyone may write a link in a comment, so it goes the way every
        // link does, where only a web address opens.
        .environment(\.openURL, OpenURLAction { url in
            `do`(.open(url.absoluteString))
            return .handled
        })
    }

    // MARK: The bar

    private func bar(_ page: WorkPage?) -> some View {
        HStack(spacing: 14) {
            Text(page?.name ?? name).fontWeight(.medium)
            Spacer(minLength: 0)
            Text(view.failure == nil ? page?.readLine(.now) ?? "" : "Couldn't be read").help(why(page))
            button("••• M", "What to do with it") { change { $0.openMenu(); return [] } }
            button((isPr ? "M-v" : "M-i").withMacKeys, "Close") { `do`(.close) }
        }
        .font(.system(size: 11)).foregroundStyle(look.dim).lineLimit(1)
        .padding(.horizontal, 12).frame(height: 30).background(look.list)
    }

    private var isPr: Bool { if case .pr = view.shown { true } else { false } }
    private var name: String { isPr ? "PR" : "Ticket" }
    private func why(_ page: WorkPage?) -> String { view.failure ?? page?.read.failed ?? "" }

    private func button(_ words: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) { Text(words).frame(height: 24) }
            .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }

    private func search(_ typed: String) -> some View {
        HStack(spacing: 6) {
            Text("/").foregroundStyle(look.dim)
            TypedText(typed: Typed(text: typed, cursor: typed.unicodeScalars.count), placeholder: "Find in it", hasKeys: model.hasKeys)
            Spacer(minLength: 0)
            button("↩", "Find it") { change { $0.find(.look) } }
            button("✕", "Leave the search") { change { $0.find(.leave) } }
        }
        .padding(.horizontal, 12).frame(height: 30).background(look.field)
    }

    // MARK: What it says

    private func read(_ page: WorkPage, isWide: Bool) -> some View {
        ScrollViewReader { scroll in
            HStack(spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        head(page, isWide: isWide)
                        if let missing = page.missing { Text(missing).foregroundStyle(look.dim) }
                        ForEach(page.cards) { card($0).id($0.id) }
                        if let left = page.left { Text(left).foregroundStyle(look.dim) }
                        ForEach(page.under) { part($0) }
                        if !isWide { facts(page) }
                    }
                    .padding(.horizontal, isWide ? 26 : 18).padding(.vertical, isWide ? 20 : 16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                if isWide {
                    Rectangle().fill(look.line).frame(width: 1)
                    ScrollView { facts(page).padding(18) }.frame(width: Self.factsWidth)
                }
            }
            .onChange(of: model.wanted.times) {
                withAnimation(.easeOut(duration: 0.15)) { scroll.scrollTo(model.wanted.id, anchor: anchor(page)) }
            }
        }
    }

    /// A card, which may be longer than the view, by its top.
    private func anchor(_ page: WorkPage) -> UnitPoint {
        page.cards.contains { $0.id == model.wanted.id } ? .top : .center
    }

    private func marked(_ words: String) -> AttributedString {
        AttributedString(words).marking(view.sought, in: look)
    }

    private func head(_ page: WorkPage, isWide: Bool) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(marked(page.title)).font(.system(size: isWide ? 20 : 17, weight: .bold))
                .textSelection(.enabled).id(WorkPage.top)
            HStack(alignment: .firstTextBaseline, spacing: 5) {
                Text((try? AttributedString(markdown: page.line)) ?? AttributedString(page.line))
                    .foregroundStyle(look.dim)
                if let lines = page.lines {
                    Text("·").foregroundStyle(look.dim)
                    changed(lines.added, lines.removed)
                }
            }
            if !page.chips.isEmpty {
                HStack(spacing: 8) {
                    ForEach(Array(page.chips.enumerated()), id: \.offset) { _, one in chip(one.words, one.tone) }
                    Text(page.why).foregroundStyle(look.dim)
                }
                .padding(.top, 8)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.bottom, 4)
    }

    private func color(_ tone: WorkPage.Tone) -> Color {
        switch tone {
        case .plain: look.text
        case .dim: look.dim
        case .good: look.green
        case .bad: look.red
        case .wait: look.yellow
        case .merged: look.purple
        }
    }

    private func chip(_ words: String, _ tone: WorkPage.Tone) -> some View {
        Text(words).font(.system(size: 11, weight: .semibold)).foregroundStyle(color(tone)).lineLimit(1)
            .padding(.horizontal, 8).frame(height: 20).background(look.chosen, in: Capsule())
    }

    private func changed(_ added: Int, _ removed: Int) -> some View {
        HStack(spacing: 5) {
            Text(verbatim: "+\(added)").foregroundStyle(look.green)
            Text(verbatim: "−\(removed)").foregroundStyle(look.red)
        }
        .fixedSize()
    }

    private static let faces = [0x8E5BD0, 0xC0567A, 0x3F7FC4, 0x3D8F6A, 0xB0703A]

    /// Someone, by the first letter of their name.
    private func face(_ name: String) -> some View {
        let hex = Self.faces[name.unicodeScalars.reduce(0) { $0 + Int($1.value) } % Self.faces.count]
        let part = { (shift: Int) in Double(hex >> shift & 0xFF) / 255 }
        return Text(name.prefix(1).uppercased()).font(.system(size: 10, weight: .bold)).foregroundStyle(.white)
            .frame(width: 20, height: 20)
            .background(Color(.sRGB, red: part(16), green: part(8), blue: part(0)), in: Circle())
            .accessibilityHidden(true)
    }

    private func card(_ card: WorkPage.Card) -> some View {
        let isChosen = card.id == view.chosen
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                by(card.name, card.said)
                if card.isAuthor { chip("Author", .plain) }
                if card.isBot { chip("Bot", .dim) }
                Spacer(minLength: 0)
                Button { click(card.id) } label: {
                    Text(isChosen ? "↩" : "•••").font(.system(size: 11)).foregroundStyle(look.dim)
                        .frame(width: 24, height: 20)
                }
                .buttonStyle(Bare()).focusable(false).lit().accessibilityLabel("What to do with it")
            }
            if let code = card.code {
                Text(code).font(.system(size: 11.5, design: .monospaced)).lineLimit(1)
                    .foregroundStyle(code.hasPrefix("+") ? look.green : code.hasPrefix("-") ? look.red : look.text)
                    .padding(.horizontal, 9).padding(.vertical, 6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(look.window, in: RoundedRectangle(cornerRadius: 6))
            }
            MarkdownView(text: card.text, diagrams: model.pictures, pictures: pictures, place: card.id)
            if card.earlier > 0 {
                Text(card.earlier == 1 ? "1 earlier reply" : "\(card.earlier) earlier replies")
                    .foregroundStyle(look.dim)
            }
            ForEach(Array(card.replies.enumerated()), id: \.offset) { at, reply in
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 7) {
                        by(reply.name, reply.said)
                        if reply.isBot { chip("Bot", .dim) }
                    }
                    MarkdownView(
                        text: reply.text, diagrams: model.pictures, pictures: pictures, place: "\(card.id)/\(at)")
                }
                .padding(.leading, 11)
                .overlay(alignment: .leading) { Rectangle().fill(look.line).frame(width: 2) }
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .background(look.card, in: RoundedRectangle(cornerRadius: 11))
        .overlay {
            RoundedRectangle(cornerRadius: 11)
                .strokeBorder(isChosen ? look.accent : look.line, lineWidth: isChosen ? 2 : 0.5)
        }
        .onRightClick { click(card.id) }
    }

    @ViewBuilder private func by(_ name: String, _ said: String) -> some View {
        face(name)
        Text(name).fontWeight(.semibold).lineLimit(1)
        Text(said).foregroundStyle(look.dim).lineLimit(1).truncationMode(.middle)
    }

    // MARK: The facts

    private func facts(_ page: WorkPage) -> some View {
        VStack(alignment: .leading, spacing: 16) { ForEach(page.facts) { part($0) } }
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func part(_ part: WorkPage.Part) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if !part.title.isEmpty {
                HStack {
                    Text(part.title).fontWeight(.semibold)
                    Spacer(minLength: 0)
                    Text(part.count).fontWeight(.medium)
                }
                .font(.system(size: 11)).foregroundStyle(look.dim).padding(.bottom, 5)
            }
            ForEach(Array(part.groups.enumerated()), id: \.offset) { _, group in
                if !group.title.isEmpty {
                    Text(group.title).font(.system(size: 11)).foregroundStyle(look.dim).padding(.top, 4)
                }
                ForEach(group.rows) { row($0).id($0.id) }
            }
            if let more = part.more { Text(more).foregroundStyle(look.dim).frame(height: 24) }
        }
        .font(.system(size: 12))
    }

    @ViewBuilder private func row(_ row: WorkPage.Row) -> some View {
        if row.url == nil {
            words(row)
        } else {
            Button { click(row.id) } label: { words(row) }
                .buttonStyle(Bare()).focusable(false).lit()
        }
    }

    private func words(_ row: WorkPage.Row) -> some View {
        let isPath = if case .lines = row.end { true } else { false }
        return HStack(spacing: 7) {
            switch row.lead {
            case .none: EmptyView()
            case .mark(let mark, let tone):
                Text(mark).fontWeight(.bold).foregroundStyle(color(tone)).frame(width: 12)
            case .face: face(row.words)
            case .name(let name): Text(name).foregroundStyle(look.dim).frame(width: 66, alignment: .leading)
            }
            Text(marked(row.words)).foregroundStyle(color(row.tone)).lineLimit(1)
                .truncationMode(isPath ? .middle : .tail).help(row.words)
            Spacer(minLength: 0)
            switch row.end {
            case .none: EmptyView()
            case .words(let words, let tone): Text(words).foregroundStyle(color(tone)).fixedSize()
            case .lines(let added, let removed): changed(added, removed)
            }
        }
        .frame(height: 24).padding(.horizontal, 4)
        .background(row.id == view.chosen ? look.chosen : .clear, in: RoundedRectangle(cornerRadius: 5))
        .padding(.horizontal, -4)
        .contentShape(Rectangle())
    }

    // MARK: Its menus

    private static let menuWidth = 340.0

    private func menu(_ menu: WorkView.Menu, in size: CGSize) -> some View {
        let width = min(Self.menuWidth, max(0, size.width - 24))
        let height = Double(menu.choices.count) * 32 + 16
        let at = menu.at ?? CGPoint(x: size.width - width - 12, y: 36)
        return ZStack(alignment: .topLeading) {
            Color.clear.contentShape(Rectangle()).onTapGesture { change { $0.closeMenu(); return [] } }
            VStack(spacing: 0) {
                ForEach(Array(menu.choices.enumerated()), id: \.offset) { place, choice in
                    let isLit = place == menu.lit
                    Button { change { $0.choose(place) } } label: {
                        HStack {
                            Text(choice.words).lineLimit(1)
                            Spacer(minLength: 0)
                            Text(choice.key).font(.system(size: 11)).opacity(0.7)
                        }
                        .foregroundStyle(isLit ? look.onAccent : look.text)
                        .padding(.horizontal, 10).frame(height: 32)
                        .background(isLit ? look.accent : .clear, in: RoundedRectangle(cornerRadius: 7))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(Bare()).focusable(false)
                    .onHover { if $0 { change { $0.light(place); return [] } } }
                }
            }
            .padding(8).frame(width: width)
            .background(look.box, in: RoundedRectangle(cornerRadius: 14))
            .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(look.line))
            .shadow(color: .black.opacity(0.35), radius: 20, y: 10)
            .offset(
                x: min(max(12, at.x), max(12, size.width - width - 12)),
                y: min(max(12, at.y), max(12, size.height - height - 12)))
        }
    }
}
