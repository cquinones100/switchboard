import SwiftUI
import SwitchboardKit

/// An empty part of the window's top, which a title bar's drag and
/// double-click work on.
struct WindowDrag: NSViewRepresentable {
    final class Area: NSView {
        override func mouseDown(with event: NSEvent) {
            guard event.clickCount == 2 else {
                window?.performDrag(with: event)
                return
            }
            switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
            case "None": break
            case "Minimize": window?.performMiniaturize(nil)
            default: window?.performZoom(nil)
            }
        }
    }

    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) {}
}

/// The tab in front, over its panes (board 242): its name, where its work
/// stands, the views of it, and what can be done to it, tinted with its color
/// under a band of it (board 271).
struct TabHeader: View {
    static let height = 84.0
    /// The middle of its first row, which the buttons over the sidebar line up
    /// with.
    static let firstRowMiddle = 26.0
    private static let firstRow = 36.0
    private static let band = 4.0

    struct Segment: Identifiable, Equatable {
        let title: String
        /// The server's command that opens it.
        let command: String
        let isLit: Bool
        let isOffered: Bool
        /// In the Mac's marks, empty with none.
        let key: String

        var id: String { command }
    }

    struct Link: Identifiable, Equatable {
        let words: String
        let url: URL?

        var id: String { words }
    }

    @Environment(\.look) private var look
    let name: String
    let place: String
    let color: Core.TabColor?
    let links: [Link]
    let segments: [Segment]
    let listKey: String
    let paletteKey: String
    /// The room the window's buttons take, with no list under them.
    let leading: CGFloat
    let stopped: [String]
    let run: (String) -> Void
    let openLink: (URL) -> Void
    let menu: (NSView) -> Void
    let toggleList: () -> Void
    let openPalette: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 14) {
                title
                Spacer(minLength: 0)
                HealthLight(stopped: stopped) { run("health") }
                MenuButton(says: "What to do with this tab", open: menu).frame(width: 22, height: 22)
                icon("sidebar.left", "Show or hide the tabs", toggleList)
                    .overlay(alignment: .bottom) { KeyChip(key: listKey).offset(y: 14) }
                icon("command", "Command palette", openPalette)
                    .overlay(alignment: .bottom) { KeyChip(key: paletteKey).offset(y: 14) }
            }
            .padding(.leading, leading).frame(height: Self.firstRow)
            // Its keys hang over the second row.
            .zIndex(1)
            ViewThatFits(in: .horizontal) {
                SegmentRow(segments: segments, fit: .roomy, run: run)
                SegmentRow(segments: segments, fit: .tight, run: run)
                SegmentRow(segments: segments, fit: .keysAlone, run: run)
            }
        }
        .padding(.top, Self.firstRowMiddle - Self.firstRow / 2).padding(.leading, 18).padding(.trailing, 14)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(WindowDrag())
        .background {
            if let color {
                look.tint(color).overlay(alignment: .top) { Color(color.rgb).frame(height: Self.band) }
            }
        }
        .overlay(alignment: .bottom) { Rectangle().fill(look.edge).frame(height: 1) }
    }

    /// The name and the place give way to the links, which stay whole.
    private var title: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(name).font(.system(size: 14, weight: .semibold)).foregroundStyle(look.text).help(name)
            HStack(spacing: 4) {
                Text(place).foregroundStyle(look.text.opacity(0.72)).help(place)
                HStack(spacing: 4) {
                    ForEach(links) { link in
                        if !(place.isEmpty && link == links.first) { Text("·").foregroundStyle(look.text.opacity(0.72)) }
                        if let url = link.url {
                            Button { openLink(url) } label: { Text(link.words).foregroundStyle(look.ring) }
                                .buttonStyle(Bare()).focusable(false).help(url.absoluteString)
                        } else {
                            Text(link.words).foregroundStyle(look.text.opacity(0.72))
                        }
                    }
                }
                .fixedSize()
            }
            .font(.system(size: 11))
        }
        .lineLimit(1)
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).font(.system(size: 13)).foregroundStyle(look.quiet)
                .frame(width: 22, height: 22)
        }
        .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }
}

/// The views of the tab, each with its key before its word.
private struct SegmentRow: View {
    enum Fit {
        case roomy, tight
        /// The words left to the mouse over them, but for one with no key.
        case keysAlone
    }

    @Environment(\.look) private var look
    let segments: [TabHeader.Segment]
    let fit: Fit
    let run: (String) -> Void

    var body: some View {
        HStack(spacing: fit == .roomy ? 2 : 0) { ForEach(segments) { segment($0) } }
            .padding(2).background(look.lit.opacity(0.6), in: RoundedRectangle(cornerRadius: 8))
    }

    private func segment(_ its: TabHeader.Segment) -> some View {
        Button { run(its.command) } label: {
            HStack(spacing: fit == .roomy ? 5 : 2) {
                if !its.key.isEmpty { cap(its) }
                if fit != .keysAlone || its.key.isEmpty {
                    Text(its.title).font(.system(size: fit == .roomy ? 12 : 10, weight: .medium))
                }
            }
            .lineLimit(1).fixedSize()
            .foregroundStyle(look.text)
            .padding(.horizontal, fit == .roomy ? 8 : fit == .tight ? 3.5 : 2).frame(height: 24)
            .background {
                if its.isLit {
                    RoundedRectangle(cornerRadius: 6).fill(look.segment).shadow(color: .black.opacity(0.22), radius: 1, y: 1)
                }
            }
        }
        .buttonStyle(Bare()).focusable(false).lit().disabled(!its.isOffered)
        .opacity(its.isOffered ? 1 : 0.45)
        .help(its.title).accessibilityLabel(its.title)
    }

    private func cap(_ its: TabHeader.Segment) -> some View {
        Text(its.key).font(.system(size: fit == .roomy ? 11 : 10, weight: .semibold))
            .foregroundStyle(its.isLit ? .white : look.quiet)
            .padding(.horizontal, fit == .roomy ? 4 : 2).frame(height: 16)
            .background(its.isLit ? look.ring : look.lit, in: RoundedRectangle(cornerRadius: 4))
    }
}

/// What quietly stopped, by how many: nothing while all is well.
struct HealthLight: View {
    @Environment(\.look) private var look
    let stopped: [String]
    let open: () -> Void

    var body: some View {
        if !stopped.isEmpty {
            Button(action: open) {
                HStack(spacing: 4) {
                    Circle().fill(look.red).frame(width: 8, height: 8)
                    Text("\(stopped.count)").font(.system(size: 11)).foregroundStyle(look.quiet)
                }
                .frame(height: 22)
            }
            .buttonStyle(Bare()).focusable(false).lit().fixedSize()
            .help(stopped.joined(separator: ", "))
            .accessibilityLabel("Stopped: \(stopped.joined(separator: ", "))")
        }
    }
}
