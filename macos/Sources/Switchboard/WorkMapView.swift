import SwiftUI
import SwitchboardKit

/// Mission control's Work map (board 269): the repositories, their branches,
/// PRs and tabs as linked nodes on a canvas to zoom and pan, with the chosen
/// one's details beside. What it shows of the map is the model's.
struct WorkMapView: View {
    let control: MissionControl
    let listing: MissionControl.Listing
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        GeometryReader { room in
            HStack(spacing: 0) {
                MapCanvas(
                    map: control.map(of: listing), chosen: chosen, hasKeys: control.focus == .list,
                    camera: control.camera, isFiltered: control.filter != nil, act: act)
                if let row = listing.chosen, let facts = control.facts(of: row) {
                    // Never more than the map keeps.
                    let width = min(control.besideWidth, room.size.width / 2)
                    Edge(width: width, isAtRight: true) { act(.list($0)) }
                    WorkPane(
                        facts: facts, scroll: control.beside, hasKeys: control.focus == .beside, act: act
                    )
                    .frame(width: width).id(row.id)
                }
            }
            .onChange(of: room.size.width / 2, initial: true) { _, now in act(.mostBeside(now)) }
        }
    }

    private var chosen: String? { control.node(chosenIn: listing, of: control.map(of: listing))?.id }
}

extension WorkMap.Tone {
    var color: Color {
        switch self {
        case .plain: .secondary.opacity(0.5)
        case .repository: Color(nsColor: .systemGray)
        case .needsYou: Color(nsColor: .systemOrange)
        case .working: Color(nsColor: .systemBlue)
        case .passed: Color(nsColor: .systemGreen)
        case .landing: Color(nsColor: .systemPurple)
        case .failed: Color(nsColor: .systemRed)
        }
    }
}

private struct MapCanvas: View {
    let map: WorkMap
    let chosen: String?
    let hasKeys: Bool
    let camera: MapCamera
    let isFiltered: Bool
    let act: (MissionControlView.Act) -> Void
    /// How far a drag under way has panned.
    @State private var dragged = CGSize.zero

    var body: some View {
        GeometryReader { room in
            ZStack(alignment: .topLeading) {
                Dots(camera: camera).contentShape(Rectangle())
                    .background(RightClick { act(.viewMenu(MissionControl.workMap)) })
                nodes
                titles
                if map.nodes.isEmpty, isFiltered { Text("Nothing matches").foregroundStyle(.secondary).padding(Scale.wide) }
            }
            .frame(width: room.size.width, height: room.size.height, alignment: .topLeading)
            .clipped().contentShape(Rectangle())
            .simultaneousGesture(pan)
            .overlay(
                Wheel(
                    pan: { act(.pan($0)) }, pinch: { act(.pinch($0, at: $1)) }))
            .overlay(alignment: .bottomLeading) { ZoomButtons(percent: camera.percent, act: act).padding(Scale.wide) }
            .overlay(alignment: .bottomTrailing) { Overview(map: map, camera: camera).padding(Scale.wide) }
            .onChange(of: room.size, initial: true) { _, now in act(.mapWindow(now)) }
        }
        .background(Color(nsColor: .textBackgroundColor))
    }

    private var pan: some Gesture {
        DragGesture(minimumDistance: 4)
            .onChanged { drag in
                let now = drag.translation
                act(.pan(CGSize(width: now.width - dragged.width, height: now.height - dragged.height)))
                dragged = now
            }
            .onEnded { _ in dragged = .zero }
    }

    /// Those the window shows, at the map's own size and then zoomed.
    private var nodes: some View {
        let shown = camera.shown.insetBy(dx: -2 * Scale.wide, dy: -2 * Scale.wide)
        return ZStack(alignment: .topLeading) {
            Path(along: map.links.filter { $0.to != chosen }).stroke(.tertiary, lineWidth: 1.5)
            Path(along: map.links.filter { $0.to == chosen }).stroke(Color.accentColor, lineWidth: 1.5)
            ForEach(map.nodes.filter { shown.intersects($0.frame) }) { node in
                NodeCard(node: node, isChosen: node.id == chosen, hasKeys: hasKeys)
                    .frame(width: node.frame.width, height: node.frame.height)
                    .modifier(
                        ItemMouse(
                            id: node.id, isChosen: node.id == chosen, press: { act(.node(node.id)) },
                            menu: { act(.nodeMenu(node.id)) })
                    )
                    .offset(x: node.frame.minX, y: node.frame.minY)
            }
        }
        .frame(width: map.size.width, height: map.size.height, alignment: .topLeading)
        .scaleEffect(camera.zoom, anchor: .topLeading)
        .offset(x: -camera.offset.x, y: -camera.offset.y)
    }

    private var titles: some View {
        ForEach(WorkMap.Column.allCases, id: \.self) { column in
            Text(column.title).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary)
                .fixedSize()
                .padding(.horizontal, Scale.lead).background(Color(nsColor: .textBackgroundColor).opacity(0.85))
                .offset(x: column.left * camera.zoom - camera.offset.x, y: Scale.pad)
        }
        .allowsHitTesting(false)
    }
}

extension Path {
    fileprivate init(along links: [WorkMap.Link]) {
        self.init()
        for link in links {
            let middle = (link.start.x + link.end.x) / 2
            move(to: link.start)
            addCurve(
                to: link.end, control1: CGPoint(x: middle, y: link.start.y),
                control2: CGPoint(x: middle, y: link.end.y))
        }
    }
}

private struct NodeCard: View {
    let node: WorkMap.Node
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        let radius = Scale.corner
        VStack(alignment: .leading, spacing: Scale.lead) {
            Text(node.title).fontWeight(.semibold)
            Text(node.under).font(.system(size: Scale.small)).foregroundStyle(.secondary)
        }
        .font(.system(size: Scale.plain)).lineLimit(1)
        .padding(.leading, Scale.pad).padding(.trailing, Scale.pad)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .background(alignment: .leading) { Rectangle().fill(node.tone.color).frame(width: 3) }
        .background(node.column == .repository ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear))
        .background(Color(nsColor: .controlBackgroundColor))
        .clipShape(RoundedRectangle(cornerRadius: radius))
        .overlay { RoundedRectangle(cornerRadius: radius).strokeBorder(.separator) }
        .overlay {
            RoundedRectangle(cornerRadius: radius)
                .strokeBorder(Color.accentColor.opacity(isChosen ? (hasKeys ? 1 : 0.5) : 0), lineWidth: 2.5)
        }
        .shadow(color: .black.opacity(0.15), radius: 3, y: 2)
        .help("\(node.title)\n\(node.under)")
    }
}

/// The canvas's dots, which move with the map.
private struct Dots: View {
    let camera: MapCamera

    var body: some View {
        Canvas { context, size in
            // Never so close that they are a tint.
            let step = max(20 * camera.zoom, 10)
            var dots = Path()
            for x in stride(from: -camera.offset.x.truncatingRemainder(dividingBy: step), to: size.width, by: step) {
                for y in stride(from: -camera.offset.y.truncatingRemainder(dividingBy: step), to: size.height, by: step) {
                    dots.addRect(CGRect(x: x, y: y, width: 1, height: 1))
                }
            }
            context.fill(dots, with: .style(.quaternary))
        }
    }
}

private struct ZoomButtons: View {
    let percent: Int
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        HStack(spacing: 0) {
            button("−", "Zoom out") { act(.zoom(.smaller)) }
            Divider()
            button("\(percent)%", "The usual size") { act(.zoom(.usual)) }.monospacedDigit()
            Divider()
            button("+", "Zoom in") { act(.zoom(.larger)) }
            Divider()
            button("Fit", "Fit the window") { act(.fitMap) }
        }
        .font(.system(size: Scale.plain)).frame(height: Scale.row)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Scale.round))
        .overlay { RoundedRectangle(cornerRadius: Scale.round).strokeBorder(.separator) }
    }

    private func button(_ words: String, _ what: String, _ does: @escaping () -> Void) -> some View {
        Button(action: does) { Text(words).padding(.horizontal, Scale.pad).frame(height: Scale.row).contentShape(Rectangle()) }
            .buttonStyle(Bare()).focusable(false).lit().help(what).accessibilityLabel(what)
    }
}

/// The whole map, small, and what of it the window shows.
private struct Overview: View {
    private static let size = CGSize(width: 112, height: 74)
    let map: WorkMap
    let camera: MapCamera

    var body: some View {
        Canvas { context, size in
            let scale = min((size.width - 2 * Scale.space) / map.size.width, (size.height - 2 * Scale.space) / max(map.size.height, 1))
            let place = { (frame: CGRect) in
                CGRect(
                    x: 6 + frame.minX * scale, y: 6 + frame.minY * scale, width: frame.width * scale,
                    height: max(frame.height * scale, 1))
            }
            for node in map.nodes {
                context.fill(Path(roundedRect: place(node.frame), cornerRadius: 1), with: .style(.tertiary))
            }
            let whole = CGRect(origin: .zero, size: map.size)
            let shown = place(camera.shown.intersection(whole))
            context.stroke(Path(roundedRect: shown, cornerRadius: 2), with: .color(.accentColor), lineWidth: 1.5)
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Scale.round))
        .overlay { RoundedRectangle(cornerRadius: Scale.round).strokeBorder(.separator) }
        .allowsHitTesting(false).accessibilityHidden(true)
    }
}

/// Takes the wheel and a pinch alone, over what takes the clicks.
private struct Wheel: NSViewRepresentable {
    let pan: (CGSize) -> Void
    let pinch: (Double, CGPoint) -> Void

    final class Catcher: NSView {
        private static let notch = 40.0
        var pan: (CGSize) -> Void = { _ in }
        var pinch: (Double, CGPoint) -> Void = { _, _ in }
        override var isFlipped: Bool { true }

        override func hitTest(_ point: NSPoint) -> NSView? {
            let type = NSApp.currentEvent?.type
            return type == .scrollWheel || type == .magnify ? super.hitTest(point) : nil
        }

        override func scrollWheel(with event: NSEvent) {
            let by = event.hasPreciseScrollingDeltas ? 1 : Self.notch
            pan(CGSize(width: event.scrollingDeltaX * by, height: event.scrollingDeltaY * by))
        }

        override func magnify(with event: NSEvent) {
            pinch(1 + event.magnification, convert(event.locationInWindow, from: nil))
        }
    }

    func makeNSView(context: Context) -> Catcher { Catcher() }
    func updateNSView(_ view: Catcher, context: Context) { (view.pan, view.pinch) = (pan, pinch) }
}

private struct WorkPane: View {
    @Environment(\.look) private var look
    let facts: MissionControl.WorkFacts
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                whole.padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                    .frame(width: room.size.width, alignment: .topLeading)
                    // A hosting view of its own, which takes none of it.
                    .environment(\.look, look).font(.system(size: Scale.text))
            }
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var whole: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(facts.title).font(.system(size: Scale.title, weight: .bold)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text(facts.about).foregroundStyle(.secondary).padding(.top, Scale.lead)
            if let state = facts.state {
                Text(state).font(.system(size: Scale.small, weight: .semibold))
                    .foregroundStyle(facts.tone == .plain ? AnyShapeStyle(.secondary) : AnyShapeStyle(facts.tone.color))
                    .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(.quaternary, in: Capsule())
                    .padding(.top, Scale.pad)
            }
            if !facts.prompt.isEmpty {
                part("Last Prompt") {
                    Text(facts.prompt).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.pad)
                        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
                        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
                }
            }
            ForEach(facts.parts, id: \.title) { shown in
                part(shown.title) {
                    if shown.lines.isEmpty { Text(shown.without).foregroundStyle(.secondary) }
                    ForEach(shown.lines, id: \.name) { line($0) }
                }
            }
            buttons.padding(.top, Scale.wide)
            if let foot = facts.foot {
                Text(foot).font(.system(size: Scale.small)).foregroundStyle(.secondary).padding(.top, Scale.wide)
            }
        }
    }

    private var buttons: some View {
        HStack(spacing: Scale.space) {
            ForEach(Array(facts.offers.enumerated()), id: \.offset) { at, offer in
                button(offer.words.withMacKeys, isFirst: at == 0) { act(.offered(offer)) }
            }
            if let merged = facts.merged { button(merged, isFirst: false) { act(.merged(of: facts.repository)) } }
        }
    }

    private func button(_ words: String, isFirst: Bool, _ does: @escaping () -> Void) -> some View {
        Button(action: does) {
            Text(words).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                .foregroundStyle(isFirst ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                .padding(.horizontal, Scale.pad).frame(height: Scale.field)
                .background(
                    isFirst ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.quaternary),
                    in: RoundedRectangle(cornerRadius: Scale.round))
        }
        .buttonStyle(Bare()).focusable(false).lit()
    }

    private func part(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary).padding(.bottom, Scale.space)
            content()
        }
        .padding(.top, Scale.wide)
    }

    private func line(_ line: MissionControl.WorkFacts.Line) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
            Text(line.name).foregroundStyle(line.words.isEmpty ? .primary : .secondary)
                .frame(minWidth: 66, alignment: .leading).fixedSize()
            Text(line.words).lineLimit(2).truncationMode(.head).textSelection(.enabled).help(line.words)
        }
        .frame(minHeight: Scale.row)
    }
}
