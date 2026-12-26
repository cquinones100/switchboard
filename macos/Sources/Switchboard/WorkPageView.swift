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
        .font(.system(size: Scale.text)).foregroundStyle(look.text)
        .background(look.window)
        .overlay {
            Rectangle().strokeBorder(look.accent, lineWidth: 2).opacity(model.hasKeys ? 1 : 0)
                .allowsHitTesting(false)
        }
        .environment(\.sought, view.sought)
        .environment(\.opensMail, false)
        // Anyone may write a link in a comment, so it goes the way every
        // link does, where only a web address opens.
        .environment(\.openURL, OpenURLAction { url in
            `do`(.open(url.absoluteString))
            return .handled
        })
    }

    // MARK: The bar

    private func bar(_ page: WorkPage?) -> some View {
        HStack(spacing: Scale.wide) {
            Text(page?.name ?? name).fontWeight(.medium)
            Spacer(minLength: 0)
            Text(view.failure == nil ? page?.readLine(.now) ?? "" : "Couldn't be read").help(why(page))
            button("••• M", "What to do with it") { change { $0.openMenu(); return [] } }
            button((isPr ? "M-v" : "M-i").withMacKeys, "Close") { `do`(.close) }
        }
        .font(.system(size: Scale.small)).foregroundStyle(look.dim).lineLimit(1)
        .padding(.horizontal, Scale.pad).frame(height: Scale.row).background(look.list)
    }

    private var isPr: Bool { if case .pr = view.shown { true } else { false } }
    private var name: String { isPr ? "PR" : "Ticket" }
    private func why(_ page: WorkPage?) -> String { view.failure ?? page?.read.failed ?? "" }

    private func button(_ words: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) { Text(words).frame(height: Scale.row) }
            .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }

    private func search(_ typed: String) -> some View {
        HStack(spacing: Scale.space) {
            Text("/").foregroundStyle(look.dim)
            TypedText(typed: Typed(text: typed, cursor: typed.unicodeScalars.count), placeholder: "Find in it", hasKeys: model.hasKeys)
                .frame(height: Scale.row).pointed(.iBeam)
            Spacer(minLength: 0)
            button("↩", "Find it") { change { $0.find(.look) } }
            button("✕", "Leave the search") { change { $0.find(.leave) } }
        }
        .padding(.horizontal, Scale.pad).frame(height: Scale.row).background(look.field)
    }

    // MARK: What it says

    private func read(_ page: WorkPage, isWide: Bool) -> some View {
        ScrollViewReader { scroll in
            HStack(spacing: 0) {
                ScrollView {
                    WorkPageColumn(
                        page: page, chosen: view.chosen, isWide: isWide, isPaired: false,
                        diagrams: model.pictures, pictures: pictures, menu: click,
                        open: { click($0.id) }
                    )
                    .padding(Scale.wide)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                if isWide {
                    Rectangle().fill(look.line).frame(width: 1)
                    ScrollView {
                        WorkPageFacts(page: page, chosen: view.chosen, isPaired: false, open: { click($0.id) })
                            .padding(Scale.wide)
                    }
                    .frame(width: Self.factsWidth)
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

    // MARK: Its menus

    private static let menuWidth = 340.0

    private func menu(_ menu: WorkView.Menu, in size: CGSize) -> some View {
        let width = min(Self.menuWidth, max(0, size.width - 2 * Scale.wide))
        let height = Double(menu.choices.count) * Scale.row + 2 * Scale.space
        let at = menu.at ?? CGPoint(x: size.width - width - Scale.wide, y: Scale.top)
        return ZStack(alignment: .topLeading) {
            Color.clear.contentShape(Rectangle()).onTapGesture { change { $0.closeMenu(); return [] } }
            VStack(spacing: 0) {
                ForEach(Array(menu.choices.enumerated()), id: \.offset) { place, choice in
                    let isLit = place == menu.lit
                    Button { change { $0.choose(place) } } label: {
                        HStack {
                            Text(choice.words).lineLimit(1)
                            Spacer(minLength: 0)
                            Text(choice.key).font(.system(size: Scale.small)).opacity(0.7)
                        }
                        .foregroundStyle(isLit ? look.onAccent : look.text)
                        .padding(.horizontal, Scale.pad).frame(height: Scale.row)
                        .background(isLit ? look.accent : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(Bare()).focusable(false)
                    .onHover { if $0 { change { $0.light(place); return [] } } }
                }
            }
            .padding(Scale.space).frame(width: width)
            .background(look.box, in: RoundedRectangle(cornerRadius: Scale.corner))
            .overlay(RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(look.line))
            .shadow(color: .black.opacity(0.35), radius: 20, y: 10)
            .offset(
                x: min(max(Scale.wide, at.x), max(Scale.wide, size.width - width - Scale.wide)),
                y: min(max(Scale.wide, at.y), max(Scale.wide, size.height - height - Scale.wide)))
        }
    }
}
