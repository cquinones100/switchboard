import PDFKit
import SwiftUI
import SwitchboardKit

/// The pictures and PDFs `switchboard look` shows beside a tab's pane:
/// boards 232 and 233.
struct LooksView: View {
    @Environment(\.look) private var look
    let looks: Looks
    @ObservedObject var pictures: Pictures
    let scroller: PDFScroller
    let openLink: (URL) -> Void
    let act: (BoxAct) -> Void
    @State private var page = 1

    private var lone: Looks.Item? { looks.items.count == 1 ? looks.items.first : nil }

    var body: some View {
        VStack(spacing: 0) {
            bar
            Divider()
            if let lone, lone.pdf {
                pdf(lone, 0).onReceive(NotificationCenter.default.publisher(for: .PDFViewPageChanged)) {
                    guard let view = $0.object as? PDFView, let now = view.currentPage else { return }
                    guard view.document === pictures.pdfs[lone.key] else { return }
                    page = (view.document?.index(for: now) ?? 0) + 1
                }
            } else {
                cards
            }
        }
        .background(look.window)
    }

    private var subtitle: String {
        guard let lone, lone.pdf, let document = pictures.pdfs[lone.key] else { return looks.subtitle }
        return ["page \(page) of \(document.pageCount)", looks.tab].filter { !$0.isEmpty }
            .joined(separator: " · ")
    }

    private var bar: some View {
        HStack(spacing: 10) {
            Text(looks.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(look.text)
            Text(subtitle).font(.system(size: 12)).foregroundStyle(look.dim)
            Spacer(minLength: 0)
            icon("ellipsis", "What to do with it") { act(.take(looks.chosen ?? looks.first)) }
            icon("xmark", "Close") { act(.close) }
        }
        .lineLimit(1).padding(.horizontal, 12).frame(height: 34).background(look.list)
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).foregroundStyle(look.dim).frame(width: 22, height: 22)
        }
        .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }

    private var cards: some View {
        ScrollViewReader { scroll in
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(Array(looks.items.enumerated()), id: \.offset) { at, item in
                        card(item, at).id(at)
                    }
                }
                .padding(14)
            }
            .onChange(of: looks.chosen ?? looks.first) {
                withAnimation(.easeOut(duration: 0.15)) { scroll.scrollTo(looks.chosen ?? looks.first) }
            }
        }
    }

    private func card(_ item: Looks.Item, _ at: Int) -> some View {
        let isChosen = at == looks.chosen
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Text(item.title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(look.text)
                if !item.pdf {
                    Text(verbatim: "\(item.width) × \(item.height)").font(.system(size: 11.5))
                        .foregroundStyle(look.dim)
                }
            }
            Group {
                if item.pdf {
                    pdf(item, at).frame(height: 480)
                } else if let image = pictures.images[item.key] {
                    // No larger than its own pixels.
                    Image(decorative: image, scale: 1).resizable().interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(maxWidth: CGFloat(item.width), alignment: .leading)
                } else {
                    Color.clear.frame(height: 120)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 6)).padding(6)
            .background(look.card, in: RoundedRectangle(cornerRadius: 10))
            .overlay {
                RoundedRectangle(cornerRadius: 10)
                    .stroke(isChosen ? look.accent : look.line, lineWidth: isChosen ? 2 : 1)
            }
            .accessibilityLabel(item.title)
        }
        .contentShape(Rectangle())
        .onTapGesture { act(.go(at)) }
        .onRightClick { act(.take(at)) }
    }

    @ViewBuilder private func pdf(_ item: Looks.Item, _ at: Int) -> some View {
        if pictures.unreadable.contains(item.key) {
            Text("This PDF can't be read").font(.system(size: 13)).foregroundStyle(look.dim)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            PDFPages(
                document: pictures.pdfs[item.key], at: at, scroller: scroller,
                background: look.list, openLink: openLink)
        }
    }
}

/// The PDFs drawn, the chosen one scrolled by the keys.
final class PDFScroller {
    /// Each PDF shown, by its place in the panel.
    fileprivate let views = NSMapTable<NSNumber, PDFView>.strongToWeakObjects()

    /// The place of the PDF a view is part of.
    func place(of view: NSView) -> Int? {
        let places = views.keyEnumerator().allObjects.compactMap { $0 as? NSNumber }
        return places.first { views.object(forKey: $0).map(view.isDescendant) == true }?.intValue
    }

    /// Whether a key moved it: half a page, a page, or with nothing else to
    /// choose, a few lines.
    func press(_ key: Key, at place: Int, isAlone: Bool) -> Bool {
        guard let view = views.object(forKey: place as NSNumber), let scroll = view.documentView?.enclosingScrollView else { return false }
        let page = scroll.contentView.bounds.height
        let by: CGFloat
        switch (key.code, key.mods) {
        case (.named("PageDown"), Mods()): by = page * 0.9
        case (.named("PageUp"), Mods()): by = -page * 0.9
        case (.char("d"), Mods(ctrl: true)): by = page / 2
        case (.char("u"), Mods(ctrl: true)): by = -page / 2
        case (.char("j"), Mods()) where isAlone, (.named("Down"), Mods()) where isAlone: by = 60
        case (.char("k"), Mods()) where isAlone, (.named("Up"), Mods()) where isAlone: by = -60
        case (.char("g"), Mods()) where isAlone, (.named("Home"), Mods()) where isAlone:
            view.goToFirstPage(nil)
            return true
        case (.char("G"), _) where isAlone, (.named("End"), Mods()) where isAlone:
            view.goToLastPage(nil)
            return true
        default: return false
        }
        let clip = scroll.contentView
        let down = view.documentView?.isFlipped == true ? by : -by
        let wanted = NSRect(
            origin: NSPoint(x: clip.bounds.minX, y: clip.bounds.minY + down), size: clip.bounds.size)
        clip.scroll(to: clip.constrainBoundsRect(wanted).origin)
        scroll.reflectScrolledClipView(clip)
        return true
    }
}

private struct PDFPages: NSViewRepresentable {
    let document: PDFDocument?
    let at: Int
    let scroller: PDFScroller
    let background: Color
    let openLink: (URL) -> Void

    /// Takes the links in the pages, which PDFKit would hand to the system
    /// whatever they name.
    final class Links: NSObject, PDFViewDelegate {
        var open: (URL) -> Void = { _ in }

        func pdfViewWillClick(onLink sender: PDFView, with url: URL) {
            if let link = WebLink.url(url.absoluteString) { open(link) }
        }
    }

    func makeCoordinator() -> Links { Links() }

    func makeNSView(context: Context) -> PDFView {
        let view = PDFView()
        view.delegate = context.coordinator
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        return view
    }

    func updateNSView(_ view: PDFView, context: Context) {
        view.backgroundColor = NSColor(background)
        context.coordinator.open = openLink
        if view.document !== document { view.document = document }
        scroller.views.setObject(view, forKey: at as NSNumber)
    }
}

/// All but the places a box on the screen under it is.
struct Holed: View {
    let holes: [CGRect]

    var body: some View {
        GeometryReader { room in
            Path { path in
                path.addRect(CGRect(origin: .zero, size: room.size))
                for hole in holes { path.addRect(hole) }
            }
            .fill(style: FillStyle(eoFill: true))
        }
    }
}
