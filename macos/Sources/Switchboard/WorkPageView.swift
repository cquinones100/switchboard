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
                .frame(height: 30).pointed(.iBeam)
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
                    WorkPageColumn(
                        page: page, chosen: view.chosen, isWide: isWide, isPaired: false,
                        diagrams: model.pictures, pictures: pictures, menu: click,
                        open: { click($0.id) }
                    )
                    .padding(.horizontal, isWide ? 26 : 18).padding(.vertical, isWide ? 20 : 16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                if isWide {
                    Rectangle().fill(look.line).frame(width: 1)
                    ScrollView {
                        WorkPageFacts(page: page, chosen: view.chosen, isPaired: false, open: { click($0.id) })
                            .padding(18)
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
